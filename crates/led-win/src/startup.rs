use std::path::Path;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::TaskScheduler::{
    ITaskFolder, ITaskService, TASK_CREATE, TASK_LOGON_INTERACTIVE_TOKEN, TASK_UPDATE,
    TaskScheduler,
};
use windows::core::{BSTR, VARIANT};

use crate::controller::is_administrator;
use crate::{current_user_sid, environment::account_matches};

const TASK_PREFIX: &str = "BiostarLedControl-";
const TASK_NOT_FOUND: i32 = 0x8007_0002u32 as i32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartupState {
    Disabled,
    Enabled,
    DifferentLocation,
}

pub fn task_name() -> Result<String, String> {
    Ok(format!("{TASK_PREFIX}{}", current_user_sid()?))
}

pub fn read_startup() -> Result<StartupState, String> {
    let sid = current_user_sid()?;
    let exe = executable()?;
    with_service(|service| {
        let folder = root_folder(service)?;
        Ok(inspect(&folder, &sid, &exe)?.unwrap_or(StartupState::Disabled))
    })
}

fn executable() -> Result<std::path::PathBuf, String> {
    std::env::current_exe().map_err(|error| format!("无法确定桌面程序路径（{error}）。"))
}

fn root_folder(service: &ITaskService) -> Result<ITaskFolder, String> {
    // Every interface and its borrowed strings stay on the initialized COM thread.
    unsafe { service.GetFolder(&BSTR::from("\\")) }.map_err(display_error)
}

// Only an absent task is safe to create. Existing tasks must be recognized even when disabled.
fn inspect(folder: &ITaskFolder, sid: &str, exe: &Path) -> Result<Option<StartupState>, String> {
    let name = BSTR::from(format!("{TASK_PREFIX}{sid}"));
    let task = match unsafe { folder.GetTask(&name) } {
        Ok(task) => task,
        Err(error) if error.code().0 == TASK_NOT_FOUND => return Ok(None),
        Err(error) => return Err(display_error(error)),
    };
    let enabled = unsafe { task.Enabled() }.map_err(display_error)?.0 != 0;
    let xml = unsafe { task.Xml() }.map_err(display_error)?.to_string();
    classify(&xml, sid, exe, enabled).map(Some)
}

const UNRECOGNIZED: &str = "同名登录任务与灯控的用户、触发器或操作不符，已保留该任务。";

fn classify(xml: &str, sid: &str, exe: &Path, enabled: bool) -> Result<StartupState, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|_| UNRECOGNIZED)?;
    let root = doc.root_element();
    fn child<'a, 'i>(
        parent: roxmltree::Node<'a, 'i>,
        name: &str,
    ) -> Option<roxmltree::Node<'a, 'i>> {
        parent.children().find(|n| n.has_tag_name(name))
    }
    let one = |collection, name| {
        let mut nodes = child(root, collection)?
            .children()
            .filter(|n| n.is_element());
        let item = nodes.next()?;
        (nodes.next().is_none() && item.has_tag_name(name)).then_some(item)
    };
    let action = one("Actions", "Exec").ok_or(UNRECOGNIZED)?;
    let trigger = one("Triggers", "LogonTrigger").ok_or(UNRECOGNIZED)?;
    let principal = one("Principals", "Principal").ok_or(UNRECOGNIZED)?;
    let settings = child(root, "Settings").ok_or(UNRECOGNIZED)?;
    let value = |node, name| child(node, name).and_then(|n| n.text()).unwrap_or_default();
    let command = Path::new(value(action, "Command"));
    let work = Path::new(value(action, "WorkingDirectory"));
    if !command.is_absolute()
        || !command.parent().is_some_and(|dir| {
            dir.as_os_str().eq_ignore_ascii_case(work.as_os_str()) || dir == work
        })
        || value(action, "Arguments") != "--startup"
        || value(trigger, "Delay") != "PT10S"
        || value(trigger, "Enabled") == "false"
        || !account_matches(value(trigger, "UserId"), sid)
        || !account_matches(value(principal, "UserId"), sid)
        || value(principal, "LogonType") != "InteractiveToken"
        || value(principal, "RunLevel") != "HighestAvailable"
        || value(settings, "MultipleInstancesPolicy") != "IgnoreNew"
        || value(settings, "ExecutionTimeLimit") != "PT0S"
        || value(settings, "DisallowStartIfOnBatteries") != "false"
        || value(settings, "StopIfGoingOnBatteries") != "false"
    {
        return Err(UNRECOGNIZED.into());
    }
    if !command.as_os_str().eq_ignore_ascii_case(exe.as_os_str()) {
        if !command
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("BiostarLedControl.Desktop.exe"))
        {
            return Err(UNRECOGNIZED.into());
        }
        return Ok(StartupState::DifferentLocation);
    }
    Ok(if enabled {
        StartupState::Enabled
    } else {
        StartupState::Disabled
    })
}

pub fn set_startup(enabled: bool) -> Result<(), String> {
    change_startup(enabled, false)
}

/// Only the explicit migration action in Settings is allowed to replace a known old location.
pub fn migrate_startup() -> Result<(), String> {
    change_startup(true, true)
}

fn change_startup(enabled: bool, migrate: bool) -> Result<(), String> {
    if !is_administrator()? {
        return Err("修改开机自启需要管理员权限。".to_owned());
    }
    let sid = current_user_sid()?;
    let exe = executable()?;
    let directory = exe.parent().ok_or("无法确定桌面程序目录。")?;
    with_service(|service| {
        let folder = root_folder(service)?;
        let existing = inspect(&folder, &sid, &exe)?;
        if (existing == Some(StartupState::DifferentLocation)) != migrate {
            return Err("登录任务路径已变更，请重新查看设置并确认迁移。".into());
        }
        let name = BSTR::from(format!("{TASK_PREFIX}{sid}"));
        if !enabled {
            if existing.is_none() {
                return Ok(());
            }
            return match unsafe { folder.DeleteTask(&name, 0) } {
                Ok(()) => Ok(()),
                Err(error) if error.code().0 == TASK_NOT_FOUND => Ok(()),
                Err(error) => Err(display_error(error)),
            };
        }
        if !exe.is_file() || exe.to_str().is_none() {
            return Err("无法定位桌面程序，请从完整的发布目录启动。".into());
        }
        let xml = BSTR::from(task_xml(&exe, directory, &sid));
        let flags = if existing.is_none() {
            TASK_CREATE
        } else {
            TASK_UPDATE
        };
        let empty = VARIANT::default();
        // The task uses the signed-in account's interactive token and stores no credentials.
        unsafe {
            folder.RegisterTask(
                &name,
                &xml,
                flags.0,
                &VARIANT::from(sid.as_str()),
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            )
        }
        .map_err(display_error)?;
        Ok(())
    })
}

fn task_xml(executable: &Path, directory: &Path, sid: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>登录 Windows 后恢复已保存的 Biostar 灯光。</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{}</UserId><Delay>PT10S</Delay></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Enabled>true</Enabled></Settings>
  <Actions Context="Author"><Exec><Command>{}</Command><Arguments>--startup</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec></Actions>
</Task>"#,
        xml_escape(sid),
        xml_escape(sid),
        xml_escape(&executable.to_string_lossy()),
        xml_escape(&directory.to_string_lossy()),
    )
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn with_service<T>(
    operation: impl FnOnce(&ITaskService) -> Result<T, String>,
) -> Result<T, String> {
    let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if result.0 < 0 {
        return Err(format!(
            "无法初始化任务计划程序 COM（HRESULT 0x{:08X}）。",
            result.0 as u32
        ));
    }
    let outcome = (|| {
        let service: ITaskService =
            unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }
                .map_err(display_error)?;
        unsafe {
            service.Connect(
                &VARIANT::default(),
                &VARIANT::default(),
                &VARIANT::default(),
                &VARIANT::default(),
            )
        }
        .map_err(display_error)?;
        operation(&service)
    })();
    unsafe {
        CoUninitialize();
    }
    outcome
}

fn display_error(error: windows::core::Error) -> String {
    format!(
        "任务计划程序操作失败（HRESULT 0x{:08X}）。",
        error.code().0 as u32
    )
}

#[cfg(test)]
mod tests {
    use super::{StartupState, task_xml, xml_escape};
    use std::path::Path;

    #[test]
    fn xml_escapes_paths_and_contains_the_required_startup_policy() {
        let xml = task_xml(
            Path::new(r"C:\Program Files\Biostar & Control.exe"),
            Path::new(r"C:\Program Files"),
            "S-1-5-21",
        );
        assert!(xml.contains("Biostar &amp; Control.exe"));
        assert!(xml.contains("<Delay>PT10S</Delay>"));
        assert!(xml.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert_eq!(xml_escape("<&>\"'"), "&lt;&amp;&gt;&quot;&apos;");
        assert_ne!(StartupState::Enabled, StartupState::DifferentLocation);
    }

    #[test]
    fn checks_single_action_trigger_identity_policy_and_path_even_when_disabled() {
        let exe = Path::new(r"D:\灯光 & 色彩\BiostarLedControl.Desktop.exe");
        let sid = "S-1-5-21-1";
        let xml = task_xml(exe, exe.parent().unwrap(), sid);
        let state = |text: &str, enabled| super::classify(text, sid, exe, enabled);
        assert_eq!(state(&xml, true), Ok(StartupState::Enabled));
        assert_eq!(state(&xml, false), Ok(StartupState::Disabled));
        assert_eq!(
            state(&xml.replace("D:", "d:"), true),
            Ok(StartupState::Enabled)
        );
        assert_eq!(
            state(&xml.replace("D:", "E:"), true),
            Ok(StartupState::DifferentLocation)
        );
        for invalid in [
            xml.replace("</Actions>", "<Exec/></Actions>"),
            xml.replace("</Triggers>", "<LogonTrigger/></Triggers>"),
            xml.replace("--startup", "--startup --other"),
            xml.replace("PT10S", "PT1S"),
            xml.replace("BiostarLedControl.Desktop.exe", "other.exe"),
            xml.replace(sid, "S-1-5-21-2"),
            xml.replace("HighestAvailable", "LeastPrivilege"),
            xml.replace("PT0S", "PT1H"),
        ] {
            assert!(state(&invalid, true).is_err());
            assert!(state(&invalid, false).is_err());
        }
    }

    #[test]
    #[ignore = "explicit Windows scheduler schema check, never registers a task"]
    fn windows_accepts_task_definition_in_memory() {
        super::with_service(|service| {
            let sid = crate::current_user_sid()?;
            let exe = super::executable()?;
            let xml = task_xml(&exe, exe.parent().unwrap(), &sid);
            let definition = unsafe { service.NewTask(0) }.map_err(super::display_error)?;
            let mut normalized = windows::core::BSTR::default();
            unsafe {
                definition
                    .SetXmlText(&windows::core::BSTR::from(xml))
                    .map_err(super::display_error)?;
                definition
                    .XmlText(&mut normalized)
                    .map_err(super::display_error)?;
            }
            assert_eq!(
                super::classify(&normalized.to_string(), &sid, &exe, true)?,
                StartupState::Enabled
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[ignore = "explicit, read-only query of the installed login task"]
    fn inspect_current_task_read_only() {
        println!(
            "Current task relative to this executable: {:?}",
            super::read_startup().unwrap()
        );
    }
}
