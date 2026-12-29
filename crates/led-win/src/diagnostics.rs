use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES,
    ERROR_SERVICE_DOES_NOT_EXIST, GetLastError, INVALID_HANDLE_VALUE, WIN32_ERROR,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_CONTINUE_PENDING, SERVICE_KERNEL_DRIVER,
    SERVICE_PAUSED, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING,
    SERVICE_STATUS_PROCESS, SERVICE_STOP_PENDING, SERVICE_STOPPED,
};

use led_core::LedZone;

pub const TARGET_MODEL: &str = "B650MP-E PRO";
pub const TARGET_MANUFACTURER: &str = "BIOSTAR Group";
pub const REFERENCE_BIOS: &str = "5.41";
pub const DRIVER_FILE_NAME: &str = "BS_LED64.sys";
pub const DRIVER_REFERENCE_HASH: &str =
    "EEE63C60B22CCE4C3C3536116798931A2FC058F1FC91D936B303EADC0D5F55D3";
pub const VIVID_PROCESS_NAMES: [&str; 2] = ["VividLEDDJ.exe", "VividLEDDJ"];
const DRIVER_SERVICE_NAME: &str = "BS_LED";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoardDiagnostics {
    pub manufacturer: String,
    pub model: String,
    pub bios_version: String,
    pub vivid_running: Result<bool, String>,
}

impl BoardDiagnostics {
    pub fn read() -> Self {
        let key = RegKey::open("HARDWARE\\DESCRIPTION\\System\\BIOS");
        let manufacturer = key
            .as_ref()
            .and_then(|key| key.query_string("BaseBoardManufacturer"))
            .unwrap_or_else(|| "未知".to_owned());
        let model = key
            .as_ref()
            .and_then(|key| key.query_string("BaseBoardProduct"))
            .unwrap_or_else(|| "未知".to_owned());
        let bios_version = key
            .as_ref()
            .and_then(|key| key.query_string("BIOSVersion"))
            .unwrap_or_else(|| "未知".to_owned());
        Self {
            manufacturer,
            model,
            bios_version,
            vivid_running: is_vivid_running(),
        }
    }

    pub fn matches_target(&self) -> bool {
        self.manufacturer.eq_ignore_ascii_case(TARGET_MANUFACTURER)
            && self.model.eq_ignore_ascii_case(TARGET_MODEL)
    }

    pub fn zones(&self) -> Vec<LedZone> {
        if self.matches_target() {
            LedZone::ALL.to_vec()
        } else {
            Vec::new()
        }
    }
}

pub fn is_vivid_running() -> Result<bool, String> {
    fn enumeration_error(code: u32) -> String {
        format!("无法确认 Vivid LED DJ 运行状态（Windows 错误 {code}）。")
    }
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return Err(enumeration_error(unsafe { GetLastError() }));
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut current = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    let mut found = false;
    let had_entries = current;
    while current {
        let name = utf16_until_nul(&entry.szExeFile);
        if VIVID_PROCESS_NAMES
            .iter()
            .any(|expected| name.eq_ignore_ascii_case(expected))
        {
            found = true;
            break;
        }
        current = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    let code = unsafe { GetLastError() };
    unsafe {
        CloseHandle(snapshot);
    }
    if !found && (!had_entries || code != ERROR_NO_MORE_FILES) {
        return Err(enumeration_error(code));
    }
    Ok(found)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DriverFileDiagnostics {
    pub file_path: PathBuf,
    pub matches_reference: bool,
    pub status: String,
}

impl DriverFileDiagnostics {
    pub fn read_installed() -> Self {
        Self::read(
            program_files_x86()
                .join("BIOSTAR")
                .join("VividLEDDJ")
                .join(DRIVER_FILE_NAME),
        )
    }

    pub fn read(file_path: impl AsRef<Path>) -> Self {
        let file_path = file_path.as_ref().to_path_buf();
        match std::fs::read(&file_path) {
            Ok(bytes) => {
                let digest = Sha256::digest(&bytes);
                let hash = hex_upper(&digest);
                let matches_reference = hash == DRIVER_REFERENCE_HASH;
                let status = if matches_reference {
                    "与核验过签名的 10.0.1808.0800 样本一致。".to_owned()
                } else {
                    "SHA-256 与核验过签名的驱动样本不一致。".to_owned()
                };
                Self {
                    file_path,
                    matches_reference,
                    status,
                }
            }
            Err(error) => {
                let status = match error.kind() {
                    std::io::ErrorKind::NotFound => format!("找不到 {DRIVER_FILE_NAME}。"),
                    _ => format!("无法读取 {DRIVER_FILE_NAME}（{error}）。"),
                };
                Self {
                    file_path,
                    matches_reference: false,
                    status,
                }
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DriverServiceDiagnostics {
    pub status: String,
    pub image_path: Option<String>,
    pub image: Option<DriverFileDiagnostics>,
    pub image_issue: Option<String>,
}

impl DriverServiceDiagnostics {
    pub fn read() -> Self {
        let manager =
            unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
        if manager.is_null() {
            return Self::unavailable(format!("查询失败（{}）", last_error_text()));
        }
        let manager = ServiceHandle(manager);
        let service_name = wide(DRIVER_SERVICE_NAME);
        let service =
            unsafe { OpenServiceW(manager.0, service_name.as_ptr(), SERVICE_QUERY_STATUS) };
        if service.is_null() {
            let code = unsafe { GetLastError() };
            let status = if code == ERROR_SERVICE_DOES_NOT_EXIST {
                "未注册".to_owned()
            } else {
                format!("查询失败（{}）", win32_error_text(code))
            };
            return Self::unavailable(status);
        }
        let service = ServiceHandle(service);
        let mut status_process = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0u32;
        let queried = unsafe {
            QueryServiceStatusEx(
                service.0,
                SC_STATUS_PROCESS_INFO,
                (&mut status_process as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
                std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut needed,
            )
        };
        if queried == 0 {
            return Self::unavailable(format!("查询失败（{}）", last_error_text()));
        }
        if status_process.dwServiceType & SERVICE_KERNEL_DRIVER == 0 {
            return Self::unavailable("服务类型异常".to_owned());
        }
        let running = status_process.dwCurrentState == SERVICE_RUNNING;
        if !running {
            let label = match status_process.dwCurrentState {
                SERVICE_STOPPED => "已停止",
                SERVICE_START_PENDING => "正在启动",
                SERVICE_STOP_PENDING => "正在停止",
                SERVICE_PAUSED => "已暂停",
                SERVICE_CONTINUE_PENDING => "正在继续",
                _ => "状态异常",
            };
            return Self::unavailable(label.to_owned());
        }
        Self::read_service_image()
    }

    fn unavailable(status: String) -> Self {
        Self {
            image_issue: Some(format!("BS_LED 驱动服务{status}。")),
            status,
            image_path: None,
            image: None,
        }
    }

    fn read_service_image() -> Self {
        let key = RegKey::open(&format!(
            "SYSTEM\\CurrentControlSet\\Services\\{DRIVER_SERVICE_NAME}"
        ));
        let image_path = key
            .as_ref()
            .and_then(|key| key.query_string("ImagePath"))
            .map(|value| value.trim().trim_matches('"').to_owned());
        let Some(image_path) = image_path.filter(|value| !value.is_empty()) else {
            return Self {
                status: "正在运行".to_owned(),
                image_path: None,
                image: None,
                image_issue: Some("BS_LED 服务缺少驱动映像路径。".to_owned()),
            };
        };

        let system_directory = system_directory();
        let expected_path = system_directory.join("drivers").join(DRIVER_FILE_NAME);
        let expected = expected_path.to_string_lossy().to_string();
        let relative = format!("System32\\drivers\\{DRIVER_FILE_NAME}");
        let allowed = [
            expected.clone(),
            format!("\\??\\{expected}"),
            format!("\\SystemRoot\\{relative}"),
            relative,
        ];
        if !allowed
            .iter()
            .any(|candidate| image_path.eq_ignore_ascii_case(candidate))
        {
            return Self {
                status: "正在运行".to_owned(),
                image_path: Some(image_path.clone()),
                image: None,
                image_issue: Some(format!("BS_LED 服务的驱动映像路径不匹配（{image_path}）。")),
            };
        }

        let image = DriverFileDiagnostics::read(&expected_path);
        let image_issue = if image.matches_reference {
            None
        } else {
            Some(format!("BS_LED 服务映像核验失败。{}", image.status))
        };
        Self {
            status: "正在运行".to_owned(),
            image_path: Some(image_path),
            image: Some(image),
            image_issue,
        }
    }
}

struct RegKey(HKEY);

impl RegKey {
    fn open(path: &str) -> Option<Self> {
        let wide_path = wide(path);
        let mut key = std::ptr::null_mut();
        let result = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                wide_path.as_ptr(),
                0,
                KEY_READ,
                &mut key,
            )
        };
        if result == 0 && !key.is_null() {
            Some(Self(key))
        } else {
            None
        }
    }

    fn query_string(&self, name: &str) -> Option<String> {
        let value_name = wide(name);
        let mut value_type = 0u32;
        let mut size = 0u32;
        let result = unsafe {
            RegQueryValueExW(
                self.0,
                value_name.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if result != 0 || !matches!(value_type, REG_SZ | REG_EXPAND_SZ) || size == 0 {
            return None;
        }
        let mut buffer = vec![0u8; size as usize];
        let result = unsafe {
            RegQueryValueExW(
                self.0,
                value_name.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                buffer.as_mut_ptr(),
                &mut size,
            )
        };
        if result != 0 || !matches!(value_type, REG_SZ | REG_EXPAND_SZ) {
            return None;
        }
        let pairs = buffer.as_chunks::<2>().0;
        let end = pairs
            .iter()
            .position(|&pair| pair == [0, 0])
            .unwrap_or(pairs.len());
        let units: Vec<u16> = pairs[..end]
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        let value = String::from_utf16_lossy(&units);
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    }
}

impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

struct ServiceHandle(SC_HANDLE);

impl Drop for ServiceHandle {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}

fn wide(value: &str) -> Vec<u16> {
    OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn utf16_until_nul(buffer: &[u16]) -> String {
    let length = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

fn program_files_x86() -> PathBuf {
    std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Program Files (x86)"))
}

fn system_directory() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    root.join("System32")
}

fn last_error_text() -> String {
    win32_error_text(unsafe { GetLastError() })
}

fn win32_error_text(code: WIN32_ERROR) -> String {
    match code {
        ERROR_ACCESS_DENIED => "访问被拒绝".to_owned(),
        ERROR_FILE_NOT_FOUND => "找不到文件".to_owned(),
        _ => format!("Windows 错误 {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_model_matching_is_case_insensitive() {
        let board = BoardDiagnostics {
            manufacturer: "biostar group".to_owned(),
            model: "b650mp-e pro".to_owned(),
            bios_version: "5.41".to_owned(),
            vivid_running: Ok(false),
        };
        assert!(board.matches_target());
        assert_eq!(board.zones(), LedZone::ALL);
    }

    #[test]
    fn utf16_extracts_process_name() {
        let buffer = [102u16, 111u16, 111u16, 0, 1, 2];
        assert_eq!(utf16_until_nul(&buffer), "foo");
    }
}
