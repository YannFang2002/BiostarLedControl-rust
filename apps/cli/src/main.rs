use std::io::{self, Write};
use std::process::ExitCode;

use led_core::{LedState, LedZone, RgbColor};
use led_win::diagnostics::{DriverFileDiagnostics, DriverServiceDiagnostics};
use led_win::{BoardCompatibility, BoardDiagnostics, LedController};

const EXIT_OK: u8 = 0;
const EXIT_USAGE: u8 = 2;
const EXIT_OPERATION_FAILED: u8 = 3;

const USAGE: &str = "\
BiostarLedControl
  probe                           显示主板、驱动和灯区状态
  probe --controller              读取两个灯区的控制器状态
  probe --controller --zone <id>   读取单个灯区的控制器状态
  set --zone <id> --color <RRGGBB> 将单个灯区设为常亮颜色
  off --zone <id>                   关闭单个灯区
";

#[derive(Debug, Eq, PartialEq)]
enum Command {
    Help,
    Probe {
        controller: bool,
        zone: Option<LedZone>,
    },
    Set {
        zone: LedZone,
        color: RgbColor,
    },
    Off {
        zone: LedZone,
    },
}

fn main() -> ExitCode {
    let mut args = Vec::new();
    for argument in std::env::args_os().skip(1) {
        match argument.into_string() {
            Ok(argument) => args.push(argument),
            Err(_) => {
                let mut error = io::stderr().lock();
                let _ = writeln!(error, "无法识别命令或参数。");
                let _ = error.write_all(USAGE.as_bytes());
                return ExitCode::from(EXIT_USAGE);
            }
        }
    }

    let stdout = io::stdout();
    let stderr = io::stderr();
    let code = execute(&args, &mut stdout.lock(), &mut stderr.lock());
    ExitCode::from(code)
}

fn execute(args: &[String], output: &mut dyn Write, error: &mut dyn Write) -> u8 {
    match parse_args(args) {
        Ok(Command::Help) => {
            let _ = output.write_all(USAGE.as_bytes());
            EXIT_OK
        }
        Ok(Command::Probe { controller, zone }) => probe(controller, zone, output, error),
        Ok(Command::Set { zone, color }) => change(zone, Some(color), output, error),
        Ok(Command::Off { zone }) => change(zone, None, output, error),
        Err(message) => usage_error(message, error),
    }
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    let string_args: Vec<&str> = args.iter().map(String::as_str).collect();
    match string_args.as_slice() {
        [] | ["-h"] | ["--help"] => Ok(Command::Help),
        ["probe"] => Ok(Command::Probe {
            controller: false,
            zone: None,
        }),
        ["probe", "--controller"] => Ok(Command::Probe {
            controller: true,
            zone: None,
        }),
        ["probe", "--controller", "--zone", id] => {
            let zone = LedZone::find(id).ok_or_else(|| zone_error(id))?;
            Ok(Command::Probe {
                controller: true,
                zone: Some(zone),
            })
        }
        ["set", "--zone", id, "--color", color] | ["set", "--color", color, "--zone", id] => {
            let zone = LedZone::find(id).ok_or_else(|| zone_error(id))?;
            let color = RgbColor::parse(color).ok_or_else(|| color_error(color))?;
            Ok(Command::Set { zone, color })
        }
        ["off", "--zone", id] => {
            let zone = LedZone::find(id).ok_or_else(|| zone_error(id))?;
            Ok(Command::Off { zone })
        }
        _ => Err("无法识别命令或参数。".to_owned()),
    }
}

fn zone_error(id: &str) -> String {
    if id.trim().is_empty() || id.starts_with("--") {
        "--zone 需要灯区 ID。".to_owned()
    } else {
        let available = LedZone::ALL
            .iter()
            .map(|zone| zone.id())
            .collect::<Vec<_>>()
            .join(", ");
        format!("未知灯区“{id}”。可用灯区：{available}。")
    }
}

fn color_error(value: &str) -> String {
    if value.trim().is_empty() || value.starts_with("--") {
        "--color 需要六位十六进制 RGB 颜色。".to_owned()
    } else {
        format!("颜色“{value}”无效。需要六位十六进制 RGB 颜色。")
    }
}

fn usage_error(message: impl AsRef<str>, error: &mut dyn Write) -> u8 {
    let _ = writeln!(error, "{}", message.as_ref());
    let _ = error.write_all(USAGE.as_bytes());
    EXIT_USAGE
}

fn change(
    zone: LedZone,
    color: Option<RgbColor>,
    output: &mut dyn Write,
    error: &mut dyn Write,
) -> u8 {
    let board = BoardDiagnostics::read();
    if let Some(blocker) = BoardCompatibility::evaluate(&board).blocker() {
        let _ = writeln!(error, "操作失败：{blocker}");
        return EXIT_OPERATION_FAILED;
    }

    let controller = match LedController::connect(&board) {
        Ok(controller) => controller,
        Err(connect_error) => {
            let _ = writeln!(error, "{} 操作失败：{}", zone.id(), connect_error.message());
            return EXIT_OPERATION_FAILED;
        }
    };
    let result = match color {
        Some(color) => controller.set_color(zone, color),
        None => controller.turn_off(zone),
    };
    match result {
        Ok(state) => {
            let _ = writeln!(output, "{}", change_message(zone, state));
            EXIT_OK
        }
        Err(change_error) => {
            let _ = writeln!(error, "{} 操作失败：{}", zone.id(), change_error.message());
            EXIT_OPERATION_FAILED
        }
    }
}

fn change_message(zone: LedZone, state: LedState) -> String {
    format!(
        "{} {}，颜色 #{}，模式 0x{:02X}。",
        zone.id(),
        if state.enabled {
            "已设为常亮"
        } else {
            "已关闭"
        },
        state.color,
        state.mode
    )
}

fn probe(
    read_controller: bool,
    selected_zone: Option<LedZone>,
    output: &mut dyn Write,
    error: &mut dyn Write,
) -> u8 {
    let board = BoardDiagnostics::read();
    let installed_driver = DriverFileDiagnostics::read_installed();
    let driver_service = DriverServiceDiagnostics::read();

    let _ = writeln!(output, "主板：{} {}", board.manufacturer, board.model);
    let _ = writeln!(output, "BIOS：{}", board.bios_version);
    let _ = writeln!(
        output,
        "目标型号：{}（{}）",
        led_win::TARGET_MODEL,
        if board.matches_target() {
            "匹配"
        } else {
            "不匹配"
        }
    );
    let _ = writeln!(output, "Vivid 安装目录的驱动：{}", installed_driver.status);
    let _ = writeln!(
        output,
        "安装目录中的驱动路径：{}",
        installed_driver.file_path.display()
    );
    let _ = writeln!(output, "BS_LED 驱动服务：{}", driver_service.status);
    if let Some(image_path) = &driver_service.image_path {
        let _ = writeln!(output, "BS_LED 配置的映像路径：{image_path}");
    }
    if let Some(image) = &driver_service.image {
        let _ = writeln!(output, "BS_LED 映像文件：{}", image.status);
    } else if let Some(issue) = &driver_service.image_issue {
        let _ = writeln!(output, "{issue}");
    }
    let _ = writeln!(
        output,
        "Vivid LED DJ：{}",
        match &board.vivid_running {
            Ok(true) => "正在运行",
            Ok(false) => "未运行",
            Err(_) => "无法确认",
        }
    );
    let zones = board.zones();
    if zones.is_empty() {
        let _ = writeln!(output, "灯区：无");
    } else {
        let zones = zones
            .iter()
            .map(|zone| format!("{}（{}）", zone.name(), zone.id()))
            .collect::<Vec<_>>()
            .join("、");
        let _ = writeln!(output, "灯区：{zones}");
    }

    let blocker = BoardCompatibility::evaluate(&board).blocker();
    if !read_controller {
        let message = blocker.unwrap_or_else(|| {
            "读取控制器需要管理员权限。运行 probe --controller 查看灯区状态。".to_owned()
        });
        let _ = writeln!(output, "{message}");
        return EXIT_OK;
    }
    if let Some(blocker) = blocker {
        let _ = writeln!(error, "操作失败：{blocker}");
        return EXIT_OPERATION_FAILED;
    }

    let zones: Vec<LedZone> = selected_zone.map_or_else(|| board.zones(), |zone| vec![zone]);
    let mut controller = None;
    let mut exit_code = EXIT_OK;
    for zone in zones {
        if controller.is_none() {
            match LedController::connect(&board) {
                Ok(connected) => controller = Some(connected),
                Err(connect_error) => {
                    let _ = writeln!(error, "{} 探测失败：{}", zone.id(), connect_error.message());
                    exit_code = EXIT_OPERATION_FAILED;
                    continue;
                }
            }
        }

        let Some(connected) = controller.as_ref() else {
            continue;
        };
        match connected.read(zone) {
            Ok(state) => {
                let _ = writeln!(
                    output,
                    "{} 读回状态为{}，颜色 #{}，模式 0x{:02X}。",
                    zone.id(),
                    if state.enabled { "开启" } else { "关闭" },
                    state.color,
                    state.mode
                );
            }
            Err(read_error) => {
                let _ = writeln!(error, "{} 探测失败：{}", zone.id(), read_error.message());
                exit_code = EXIT_OPERATION_FAILED;
            }
        }
    }
    exit_code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_help_probe_and_write_forms() {
        assert_eq!(parse_args(&[]), Ok(Command::Help));
        assert_eq!(parse_args(&["-h".to_owned()]), Ok(Command::Help));
        assert_eq!(parse_args(&["--help".to_owned()]), Ok(Command::Help));
        assert_eq!(
            parse_args(&["probe".to_owned()]),
            Ok(Command::Probe {
                controller: false,
                zone: None
            })
        );
        assert_eq!(
            parse_args(&["probe".to_owned(), "--controller".to_owned()]),
            Ok(Command::Probe {
                controller: true,
                zone: None
            })
        );
        assert_eq!(
            parse_args(&[
                "probe".to_owned(),
                "--controller".to_owned(),
                "--zone".to_owned(),
                "LED-IO".to_owned()
            ]),
            Ok(Command::Probe {
                controller: true,
                zone: Some(LedZone::Io)
            })
        );
        assert_eq!(
            parse_args(&[
                "set".to_owned(),
                "--zone".to_owned(),
                "LED-H1".to_owned(),
                "--color".to_owned(),
                "ff8000".to_owned()
            ]),
            Ok(Command::Set {
                zone: LedZone::RgbHeader,
                color: RgbColor::new(255, 128, 0)
            })
        );
        assert_eq!(
            parse_args(&[
                "set".to_owned(),
                "--color".to_owned(),
                "00ff80".to_owned(),
                "--zone".to_owned(),
                "led-io".to_owned()
            ]),
            Ok(Command::Set {
                zone: LedZone::Io,
                color: RgbColor::new(0, 255, 128)
            })
        );
        assert_eq!(
            parse_args(&["off".to_owned(), "--zone".to_owned(), "led-io".to_owned()]),
            Ok(Command::Off { zone: LedZone::Io })
        );
    }

    #[test]
    fn rejects_incomplete_commands_unknown_zones_and_invalid_colors() {
        assert_eq!(
            parse_args(&["unknown".to_owned()]),
            Err("无法识别命令或参数。".to_owned())
        );
        assert_eq!(
            parse_args(&["set".to_owned(), "--zone".to_owned(), "led-h1".to_owned()]),
            Err("无法识别命令或参数。".to_owned())
        );
        assert_eq!(
            parse_args(&[
                "probe".to_owned(),
                "--controller".to_owned(),
                "--zone".to_owned(),
                "--controller".to_owned()
            ]),
            Err("--zone 需要灯区 ID。".to_owned())
        );
        assert_eq!(
            parse_args(&[
                "probe".to_owned(),
                "--controller".to_owned(),
                "--zone".to_owned(),
                "unknown".to_owned()
            ]),
            Err("未知灯区“unknown”。可用灯区：led-h1, led-io。".to_owned())
        );
        for color in ["FFF", "GG0000", "#FF0000", "FF000000"] {
            assert_eq!(
                parse_args(&[
                    "set".to_owned(),
                    "--zone".to_owned(),
                    "led-h1".to_owned(),
                    "--color".to_owned(),
                    color.to_owned()
                ]),
                Err(format!("颜色“{color}”无效。需要六位十六进制 RGB 颜色。"))
            );
        }
    }

    #[test]
    fn help_goes_to_stdout_and_lists_write_commands() {
        let mut output = Vec::new();
        let mut error = Vec::new();
        assert_eq!(
            execute(&["--help".to_owned()], &mut output, &mut error),
            EXIT_OK
        );
        assert_eq!(String::from_utf8(output).unwrap(), USAGE);
        assert!(error.is_empty());
        assert!(USAGE.contains("set --zone"));
        assert!(USAGE.contains("off --zone"));
    }

    #[test]
    fn confirmed_write_results_show_the_zone_state() {
        assert_eq!(
            change_message(
                LedZone::RgbHeader,
                LedState::new(true, 0x81, RgbColor::new(255, 0, 0), true)
            ),
            "led-h1 已设为常亮，颜色 #FF0000，模式 0x81。"
        );
        assert_eq!(
            change_message(
                LedZone::Io,
                LedState::new(false, 0x89, RgbColor::new(0, 255, 0), true)
            ),
            "led-io 已关闭，颜色 #00FF00，模式 0x89。"
        );
    }

    #[test]
    fn usage_errors_go_to_stderr_with_exit_code_two() {
        let mut output = Vec::new();
        let mut error = Vec::new();
        assert_eq!(
            execute(&["unknown".to_owned()], &mut output, &mut error),
            EXIT_USAGE
        );
        assert!(output.is_empty());
        let error = String::from_utf8(error).unwrap();
        assert!(error.starts_with("无法识别命令或参数。\nBiostarLedControl\n"));
    }
}
