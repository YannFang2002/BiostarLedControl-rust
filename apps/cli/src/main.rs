use std::io::{self, Write};
use std::process::ExitCode;

use led_core::LedZone;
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
";

#[derive(Debug, Eq, PartialEq)]
enum Command {
    Help,
    Probe {
        controller: bool,
        zone: Option<LedZone>,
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

fn usage_error(message: impl AsRef<str>, error: &mut dyn Write) -> u8 {
    let _ = writeln!(error, "{}", message.as_ref());
    let _ = error.write_all(USAGE.as_bytes());
    EXIT_USAGE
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
        if board.vivid_running {
            "正在运行"
        } else {
            "未运行"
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
    fn parses_help_and_read_only_probe_forms() {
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
    }

    #[test]
    fn rejects_unknown_commands_and_zone_values() {
        assert_eq!(
            parse_args(&["set".to_owned()]),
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
    }

    #[test]
    fn help_goes_to_stdout_without_claiming_write_commands() {
        let mut output = Vec::new();
        let mut error = Vec::new();
        assert_eq!(
            execute(&["--help".to_owned()], &mut output, &mut error),
            EXIT_OK
        );
        assert_eq!(String::from_utf8(output).unwrap(), USAGE);
        assert!(error.is_empty());
        assert!(!USAGE.contains("set --zone"));
        assert!(!USAGE.contains("off --zone"));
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
