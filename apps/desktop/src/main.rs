mod lifecycle;
mod model;
mod native;
mod simulation;
mod view;

use std::process::ExitCode;

use led_core::LedZone;
use led_win::Acquire;
use model::DesktopModel;
use native::{AppEvent, NativeApp};
use winit::event_loop::EventLoop;

#[derive(Debug, Default)]
struct LaunchOptions {
    startup: bool,
    zone: Option<LedZone>,
}

fn main() -> ExitCode {
    match launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err((label, code)) => {
            eprintln!("{label}");
            eprintln!("用法：BiostarLedControl.Desktop.exe [--startup] [--zone led-h1|led-io]");
            ExitCode::from(code)
        }
    }
}

fn launch() -> Result<(), (String, u8)> {
    let options = parse_options(std::env::args().skip(1)).map_err(|error| (error, 2))?;
    let Acquire::Primary(single_instance) =
        led_win::acquire_prototype(!options.startup).map_err(|error| (error, 1))?
    else {
        return Ok(());
    };
    let profiles = simulation::SimulatedDevice::prototype_profiles();
    let runtime = simulation::SimulatedDevice::spawn(profiles).map_err(|error| (error, 1))?;
    let snapshot = simulation::initialize_runtime(&runtime, options.startup, options.zone)
        .map_err(|error| (error, 1))?;
    let mut model = DesktopModel::new(snapshot);
    if let Some(zone) = options.zone {
        model.select_zone(zone);
    }

    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .map_err(|error| (format!("无法启动窗口事件循环（{error}）。"), 1))?;
    let proxy = event_loop.create_proxy();
    native::install_tray_handlers(proxy.clone());
    let show_proxy = event_loop.create_proxy();
    let mut single_instance = single_instance;
    single_instance
        .listen(move || {
            let _ = show_proxy.send_event(AppEvent::Show);
        })
        .map_err(|error| (error, 1))?;
    let mut app = NativeApp::new(runtime, model, proxy, options.startup, single_instance);
    event_loop
        .run_app(&mut app)
        .map_err(|error| (format!("桌面事件循环异常退出（{error}）。"), 1))
}

fn parse_options(args: impl IntoIterator<Item = String>) -> Result<LaunchOptions, String> {
    let mut options = LaunchOptions::default();
    let mut args = args.into_iter();
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--startup" => options.startup = true,
            "--zone" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--zone 缺少灯区 ID。".to_owned())?;
                options.zone =
                    Some(LedZone::find(&value).ok_or_else(|| format!("未知灯区：{value}"))?);
            }
            "-h" | "--help" => {
                println!(
                    "Biostar 灯控 P2 模拟桌面原型\n\
                     --startup        只创建托盘并恢复模拟配置\n\
                     --zone ID        选择 led-h1 或 led-io\n\
                     -h, --help       显示帮助"
                );
                std::process::exit(0);
            }
            _ => return Err(format!("未知参数：{argument}")),
        }
    }
    Ok(options)
}
