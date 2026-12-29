mod lifecycle;
mod model;
mod native;
#[cfg(feature = "simulation-only")]
mod qa;
mod renderer;
mod settings;
mod simulation;
mod view;

use led_core::LedZone;
use led_runtime::{LightingProfiles, PlaybackRequest, PlaybackRuntime, SystemClock};
use led_win::{Acquire, HardwareDevice};
use model::DesktopModel;
use native::{AppEvent, NativeApp};
use std::process::ExitCode;
use winit::event_loop::EventLoop;

const HELP: &str = "Biostar 灯控桌面\n\n--zone ID     手动启动并读取 led-h1 或 led-io\n--startup     仅启动托盘，恢复已保存的灯光\n--simulation  使用隔离的模拟设备和配置\n-h, --help    显示帮助";

#[derive(Debug, Default, PartialEq, Eq)]
struct LaunchOptions {
    startup: bool,
    zone: Option<LedZone>,
    simulation: bool,
}

pub fn run() -> ExitCode {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| "参数必须是有效的 Unicode 文本。".to_owned())
        })
        .collect::<Result<Vec<_>, _>>();
    let options = match arguments.and_then(parse_options) {
        Ok(Some(options)) => options,
        Ok(None) => {
            led_win::tray::report(HELP, false);
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            led_win::tray::report(&format!("{message}\n\n{HELP}"), true);
            return ExitCode::from(2);
        }
    };
    let silent = options.startup;
    match launch(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if !silent {
                led_win::tray::report(&error, true);
            }
            ExitCode::FAILURE
        }
    }
}

fn launch(options: LaunchOptions) -> Result<(), String> {
    let acquired = if options.simulation {
        led_win::acquire_prototype(!options.startup)?
    } else {
        led_win::acquire_desktop(!options.startup)?
    };
    let Acquire::Primary(mut instance) = acquired else {
        return Ok(());
    };
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .map_err(|error| format!("无法启动窗口事件循环（{error}）。"))?;
    let proxy = event_loop.create_proxy();
    let worker_proxy = proxy.clone();
    let notify = move |event| {
        let _ = worker_proxy.send_event(AppEvent::Playback(event));
    };
    let runtime = if options.simulation {
        PlaybackRuntime::spawn_with(
            simulation::SimulatedDevice::default,
            SystemClock::default(),
            simulation::SimulatedDevice::prototype_profiles()?,
            notify,
        )
    } else {
        let path = led_win::local_app_data()?
            .join("BiostarLedControl")
            .join("lighting.json");
        PlaybackRuntime::spawn_with(
            HardwareDevice::default,
            SystemClock::default(),
            LightingProfiles::new(path),
            notify,
        )
    }?;
    let model = DesktopModel::loading(
        options.zone.unwrap_or(LedZone::RgbHeader),
        options.simulation,
    );
    let show_proxy = proxy.clone();
    instance.listen(move || {
        let _ = show_proxy.send_event(AppEvent::Show);
    })?;
    let request = PlaybackRequest::Initialize {
        auto_start: options.startup,
        initial_zone: options.zone,
    };
    let mut app = NativeApp::new(runtime, model, proxy, request, instance);
    event_loop
        .run_app(&mut app)
        .map_err(|error| format!("桌面事件循环异常退出（{error}）。"))?;
    app.outcome()
}

fn parse_options(args: Vec<String>) -> Result<Option<LaunchOptions>, String> {
    if matches!(args.as_slice(), [arg] if arg=="-h" || arg=="--help") {
        return Ok(None);
    }
    let mut options = LaunchOptions::default();
    let mut args = args.into_iter();
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--startup" if !options.startup => options.startup = true,
            "--simulation" if !options.simulation => options.simulation = true,
            "--zone" if options.zone.is_none() => {
                let value = args
                    .next()
                    .ok_or_else(|| "--zone 缺少灯区 ID。".to_owned())?;
                options.zone =
                    Some(LedZone::find(&value).ok_or_else(|| format!("未知灯区 {value}。"))?);
            }
            _ => return Err(format!("未知或重复参数 {argument}。")),
        }
    }
    if options.startup && options.zone.is_some() {
        return Err("--startup 和 --zone 不能同时使用。".into());
    }
    options.simulation |= cfg!(feature = "simulation-only");
    Ok(Some(options))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(args: &str) -> Result<Option<LaunchOptions>, String> {
        parse_options(args.split_whitespace().map(str::to_owned).collect())
    }
    #[test]
    fn help_invalid_and_ambiguous_options_never_start_playback() {
        assert_eq!(parse("-h"), Ok(None));
        assert_eq!(parse("--help"), Ok(None));
        for args in [
            "--zone",
            "--zone unknown",
            "--startup --zone led-io",
            "--startup --startup",
            "--startup --help",
            "--zone led-h1 --zone led-io",
        ] {
            assert!(parse(args).is_err());
        }
    }
    #[test]
    fn simulation_is_explicit_or_forced_by_the_qa_build() {
        let plain = parse("").unwrap().unwrap();
        assert_eq!(plain.simulation, cfg!(feature = "simulation-only"));
        assert!(!plain.startup);
        assert!(parse("--simulation --startup").unwrap().unwrap().simulation);
        assert_eq!(
            parse("--simulation --zone LED-IO").unwrap().unwrap().zone,
            Some(LedZone::Io)
        );
    }
}
