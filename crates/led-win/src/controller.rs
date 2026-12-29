use std::fmt;
use std::path::PathBuf;

use led_core::{ApplyResult, HeaderRegisters, LedState, LedZone, RegisterError, RgbColor};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::diagnostics::{BoardDiagnostics, is_vivid_running};
use crate::pawnio::{
    BOARD_SMBUS_PCI_IDENTITY, LED_CONTROLLER_ADDRESS, PAWNIO_LIBRARY_NAME, PAWNIO_MODULE_HASH,
    PAWNIO_MODULE_NAME, PawnIo,
};
use crate::smbus::SmbusLock;

const SMBUS_READ: u64 = 1;
const SMBUS_WRITE: u64 = 0;
const SMBUS_BYTE_DATA: u64 = 2;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LedError {
    message: String,
}

impl LedError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for LedError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for LedError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BoardCompatibility {
    Compatible,
    UnsupportedBoard { manufacturer: String, model: String },
    UnsupportedBios { current: String },
    VividRunning,
    VividUnknown(String),
}

impl BoardCompatibility {
    pub fn evaluate(board: &BoardDiagnostics) -> Self {
        if !board.matches_target() {
            return Self::UnsupportedBoard {
                manufacturer: board.manufacturer.clone(),
                model: board.model.clone(),
            };
        }
        if board.bios_version != crate::diagnostics::REFERENCE_BIOS {
            return Self::UnsupportedBios {
                current: board.bios_version.clone(),
            };
        }
        match &board.vivid_running {
            Ok(false) => Self::Compatible,
            Ok(true) => Self::VividRunning,
            Err(error) => Self::VividUnknown(error.clone()),
        }
    }

    pub fn blocker(&self) -> Option<String> {
        match self {
            Self::Compatible => None,
            Self::UnsupportedBoard {
                manufacturer,
                model,
            } => Some(format!(
                "当前主板为 {manufacturer} {model}。目标型号为 {}。",
                crate::diagnostics::TARGET_MODEL
            )),
            Self::UnsupportedBios { current } => Some(format!(
                "当前 BIOS 为 {current}。此灯控配置适用于 BIOS {}。",
                crate::diagnostics::REFERENCE_BIOS
            )),
            Self::VividRunning => Some("Vivid LED DJ 正在运行。退出后可连接灯区。".to_owned()),
            Self::VividUnknown(message) => Some(message.clone()),
        }
    }
}

pub struct LedController {
    module: Vec<u8>,
    pawnio: PawnIo,
}

impl LedController {
    pub fn connect(board: &BoardDiagnostics) -> Result<Self, LedError> {
        if let Some(blocker) = BoardCompatibility::evaluate(board).blocker() {
            return Err(LedError::new(blocker));
        }

        let library_path = pawnio_library_path().map_err(LedError::new)?;
        if !library_path.is_file() {
            return Err(LedError::new("找不到已安装的 PawnIO 库。"));
        }

        let module_path = module_path().map_err(LedError::new)?;
        if !module_path.is_file() {
            return Err(LedError::new(format!(
                "缺少签名的 PawnIO 模块 {PAWNIO_MODULE_NAME}。请按 README 准备模块。"
            )));
        }
        let module = std::fs::read(&module_path).map_err(|error| {
            LedError::new(format!(
                "无法读取签名的 PawnIO 模块 {PAWNIO_MODULE_NAME}（{error}）。"
            ))
        })?;
        if sha256_upper(&module) != PAWNIO_MODULE_HASH {
            return Err(LedError::new(format!(
                "{PAWNIO_MODULE_NAME} 的 SHA-256 与参考模块不匹配。"
            )));
        }

        if !is_administrator().map_err(LedError::new)? {
            return Err(LedError::new("PawnIO 灯控需要以管理员身份运行。"));
        }

        let pawnio = PawnIo::load(&library_path).map_err(LedError::new)?;
        Ok(Self { module, pawnio })
    }

    pub fn read(&self, zone: LedZone) -> Result<LedState, LedError> {
        self.with_session(|session| {
            HeaderRegisters::read(zone, |register| {
                self.read_register(session, register)
                    .map_err(RegisterError::Io)
            })
            .map_err(|error| LedError::new(error.to_string()))
        })
    }

    pub fn set_color(&self, zone: LedZone, color: RgbColor) -> Result<LedState, LedError> {
        self.apply_single(zone, Some(color))
    }

    pub fn turn_off(&self, zone: LedZone) -> Result<LedState, LedError> {
        self.apply_single(zone, None)
    }

    pub fn apply(&self, colors: &[(LedZone, Option<RgbColor>)]) -> Result<ApplyResult, LedError> {
        self.with_session(|session| {
            HeaderRegisters::apply(
                colors,
                |register| {
                    self.read_register(session, register)
                        .map_err(RegisterError::Io)
                },
                |register, value| {
                    self.write_register(session, register, value)
                        .map_err(RegisterError::Io)
                },
            )
            .map_err(|error| LedError::new(error.to_string()))
        })
    }

    fn apply_single(&self, zone: LedZone, color: Option<RgbColor>) -> Result<LedState, LedError> {
        self.apply(&[(zone, color)])?
            .into_iter()
            .next()
            .map(|(_, state)| state)
            .ok_or_else(|| LedError::new("控制器事务没有返回灯区确认状态。"))
    }

    fn with_session<T>(
        &self,
        operation: impl FnOnce(&crate::pawnio::Session<'_>) -> Result<T, LedError>,
    ) -> Result<T, LedError> {
        let _lock = SmbusLock::acquire().map_err(LedError::new)?;
        if is_vivid_running().map_err(LedError::new)? {
            return Err(LedError::new("Vivid LED DJ 已启动。退出后可重新连接灯区。"));
        }

        let session = self.pawnio.open_session().map_err(LedError::new)?;
        self.pawnio
            .load_module(&session, &self.module)
            .map_err(LedError::new)?;
        self.verify_identity(&session)?;
        operation(&session)
    }

    fn verify_identity(&self, session: &crate::pawnio::Session<'_>) -> Result<(), LedError> {
        let mut identity = [u64::MAX; 3];
        self.pawnio
            .execute(
                session,
                "ioctl_identity",
                &[],
                &mut identity,
                "核验 AMD SMBus 控制器",
            )
            .map_err(LedError::new)?;
        validate_identity(&identity).map_err(LedError::new)
    }

    fn read_register(
        &self,
        session: &crate::pawnio::Session<'_>,
        register: u8,
    ) -> Result<u8, String> {
        let request = read_request(register);
        let mut result = [u64::MAX];
        let operation = format!("读取状态寄存器 0x{register:02X}");
        self.pawnio.execute(
            session,
            "ioctl_smbus_xfer",
            &request,
            &mut result,
            &operation,
        )?;
        byte_data_result(result[0])
    }

    fn write_register(
        &self,
        session: &crate::pawnio::Session<'_>,
        register: u8,
        value: u8,
    ) -> Result<(), String> {
        let request = write_request(register, value);
        let mut result = [];
        let operation = format!("写入灯控寄存器 0x{register:02X}");
        self.pawnio.execute(
            session,
            "ioctl_smbus_xfer",
            &request,
            &mut result,
            &operation,
        )
    }
}

fn pawnio_library_path() -> Result<PathBuf, String> {
    Ok(crate::environment::program_files()?
        .join("PawnIO")
        .join(PAWNIO_LIBRARY_NAME))
}

fn module_path() -> Result<PathBuf, String> {
    let executable =
        std::env::current_exe().map_err(|error| format!("无法确定当前程序路径（{error}）。"))?;
    executable
        .parent()
        .map(|directory| directory.join(PAWNIO_MODULE_NAME))
        .ok_or_else(|| "无法确定当前程序目录。".to_owned())
}

fn sha256_upper(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect()
}

fn validate_identity(identity: &[u64; 3]) -> Result<(), String> {
    if identity[2] == BOARD_SMBUS_PCI_IDENTITY {
        Ok(())
    } else {
        Err("AMD SMBus 控制器与本机参考主板的 PCI 标识不匹配。".to_owned())
    }
}

fn read_request(register: u8) -> [u64; 4] {
    [
        LED_CONTROLLER_ADDRESS,
        SMBUS_READ,
        u64::from(register),
        SMBUS_BYTE_DATA,
    ]
}

fn write_request(register: u8, value: u8) -> [u64; 5] {
    [
        LED_CONTROLLER_ADDRESS,
        SMBUS_WRITE,
        u64::from(register),
        SMBUS_BYTE_DATA,
        u64::from(value),
    ]
}

fn byte_data_result(value: u64) -> Result<u8, String> {
    u8::try_from(value).map_err(|_| "控制器返回了无效的 SMBus 字节数据。".to_owned())
}

pub(crate) fn process_token() -> Result<TokenHandle, String> {
    let mut raw_token: HANDLE = std::ptr::null_mut();
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token) };
    if opened == 0 {
        return Err(format!(
            "无法检查当前进程的管理员权限（Windows 错误 {}）。",
            unsafe { windows_sys::Win32::Foundation::GetLastError() }
        ));
    }
    if raw_token.is_null() {
        return Err("无法检查当前进程的管理员权限（令牌句柄为空）。".to_owned());
    }
    Ok(TokenHandle(raw_token))
}

pub fn is_administrator() -> Result<bool, String> {
    let token = process_token()?;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0u32;
    let queried = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    if queried == 0 {
        return Err(format!(
            "无法检查当前进程的管理员权限（Windows 错误 {}）。",
            unsafe { windows_sys::Win32::Foundation::GetLastError() }
        ));
    }
    if returned as usize != std::mem::size_of::<TOKEN_ELEVATION>() {
        return Err("无法检查当前进程的管理员权限（返回数据长度异常）。".to_owned());
    }
    Ok(elevation.TokenIsElevated != 0)
}

pub(crate) struct TokenHandle(pub(crate) HANDLE);

impl Drop for TokenHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(manufacturer: &str, model: &str, bios: &str, vivid: bool) -> BoardDiagnostics {
        BoardDiagnostics {
            manufacturer: manufacturer.to_owned(),
            model: model.to_owned(),
            bios_version: bios.to_owned(),
            vivid_running: Ok(vivid),
        }
    }

    #[test]
    fn cannot_prove_vivid_is_absent_blocks_controller_access() {
        let mut info = board("BIOSTAR Group", "B650MP-E PRO", "5.41", false);
        info.vivid_running = Err("无法枚举进程".into());
        assert_eq!(
            BoardCompatibility::evaluate(&info).blocker().as_deref(),
            Some("无法枚举进程")
        );
    }

    #[test]
    fn compatibility_reports_first_blocker_in_reference_order() {
        let wrong_board = board("Other", "Board", "1.0", true);
        assert!(matches!(
            BoardCompatibility::evaluate(&wrong_board),
            BoardCompatibility::UnsupportedBoard { .. }
        ));

        let wrong_bios = board("BIOSTAR Group", "B650MP-E PRO", "5.40", true);
        assert_eq!(
            BoardCompatibility::evaluate(&wrong_bios),
            BoardCompatibility::UnsupportedBios {
                current: "5.40".to_owned()
            }
        );

        let vivid = board("biostar group", "b650mp-e pro", "5.41", true);
        assert_eq!(
            BoardCompatibility::evaluate(&vivid),
            BoardCompatibility::VividRunning
        );

        let compatible = board("BIOSTAR Group", "B650MP-E PRO", "5.41", false);
        assert_eq!(
            BoardCompatibility::evaluate(&compatible),
            BoardCompatibility::Compatible
        );
        assert_eq!(BoardCompatibility::Compatible.blocker(), None);
    }

    #[test]
    fn compatibility_messages_match_the_reference_wording() {
        let unsupported_board = board("Other", "Board", "1.0", false);
        assert_eq!(
            BoardCompatibility::evaluate(&unsupported_board)
                .blocker()
                .unwrap(),
            "当前主板为 Other Board。目标型号为 B650MP-E PRO。"
        );
        let unsupported_bios = board("BIOSTAR Group", "B650MP-E PRO", "1.0", false);
        assert_eq!(
            BoardCompatibility::evaluate(&unsupported_bios)
                .blocker()
                .unwrap(),
            "当前 BIOS 为 1.0。此灯控配置适用于 BIOS 5.41。"
        );
        assert_eq!(
            BoardCompatibility::VividRunning.blocker().unwrap(),
            "Vivid LED DJ 正在运行。退出后可连接灯区。"
        );
    }

    #[test]
    fn read_request_uses_byte_data_read_at_the_lcd_address() {
        assert_eq!(read_request(0x97), [0x58, 1, 0x97, 2]);
        assert_eq!(read_request(0xA5), [0x58, 1, 0xA5, 2]);
    }

    #[test]
    fn write_request_uses_byte_data_write_at_the_lcd_address() {
        assert_eq!(write_request(0x97, 0x26), [0x58, 0, 0x97, 2, 0x26]);
        assert_eq!(write_request(0xA5, 0xFF), [0x58, 0, 0xA5, 2, 0xFF]);
    }

    #[test]
    fn byte_data_accepts_full_byte_and_rejects_larger_values() {
        assert_eq!(byte_data_result(0xFF), Ok(0xFF));
        assert!(byte_data_result(0x100).is_err());
        assert!(byte_data_result(u64::MAX).is_err());
    }

    #[test]
    fn identity_requires_the_reference_pci_value_in_slot_three() {
        assert!(validate_identity(&[0, 0, BOARD_SMBUS_PCI_IDENTITY]).is_ok());
        assert!(validate_identity(&[0, BOARD_SMBUS_PCI_IDENTITY, 0]).is_err());
        assert!(validate_identity(&[0, 0, BOARD_SMBUS_PCI_IDENTITY + 1]).is_err());
    }

    #[test]
    fn sha256_is_formatted_as_uppercase_hex() {
        assert_eq!(
            sha256_upper(b"abc"),
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        );
    }

    #[test]
    fn library_path_is_restricted_to_program_files() {
        let path = pawnio_library_path().unwrap();
        assert!(path.is_absolute());
        assert!(path.ends_with(r"PawnIO\PawnIOLib.dll"));
        assert_eq!(
            path.parent().unwrap().parent().unwrap(),
            crate::environment::program_files().unwrap()
        );
    }
}
