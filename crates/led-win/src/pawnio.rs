use std::ffi::{CString, OsStr};
use std::marker::PhantomData;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{FARPROC, FreeLibrary, GetLastError, HANDLE, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

pub const PAWNIO_LIBRARY_NAME: &str = "PawnIOLib.dll";
pub const PAWNIO_MODULE_NAME: &str = "SmbusPIIX4.bin";
pub const PAWNIO_MODULE_HASH: &str =
    "91F9B4B1C39E3D399CE48477A89D8F6BD3E58A2241064A4DAEC3A1513DFF56E5";
pub const BOARD_SMBUS_PCI_IDENTITY: u64 = 0x370D_1565_790B_1022;
pub const LED_CONTROLLER_ADDRESS: u64 = 0x58;

type Hr = i32;
type OpenFn = unsafe extern "system" fn(*mut *mut std::ffi::c_void) -> Hr;
type LoadFn = unsafe extern "system" fn(HANDLE, *const u8, usize) -> Hr;
type ExecuteFn = unsafe extern "system" fn(
    HANDLE,
    *const u8,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> Hr;
type CloseFn = unsafe extern "system" fn(HANDLE) -> Hr;

pub struct PawnIo {
    library: HMODULE,
    open: OpenFn,
    load: LoadFn,
    execute: ExecuteFn,
    close: CloseFn,
}

impl PawnIo {
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err("找不到已安装的 PawnIO 库。".to_owned());
        }
        let wide_path: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let library = unsafe {
            LoadLibraryExW(
                wide_path.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if library.is_null() {
            let code = unsafe { GetLastError() };
            return Err(format!(
                "此 PawnIO 安装缺少可用的 Windows x64 库（Windows 错误 {code}）。"
            ));
        }

        let symbols = (|| {
            let open = unsafe { load_symbol::<OpenFn>(library, "pawnio_open") }?;
            let load = unsafe { load_symbol::<LoadFn>(library, "pawnio_load") }?;
            let execute = unsafe { load_symbol::<ExecuteFn>(library, "pawnio_execute") }?;
            let close = unsafe { load_symbol::<CloseFn>(library, "pawnio_close") }?;
            Ok((open, load, execute, close))
        })();
        let (open, load, execute, close) = match symbols {
            Ok(symbols) => symbols,
            Err(error) => {
                unsafe {
                    FreeLibrary(library);
                }
                return Err(error);
            }
        };
        Ok(Self {
            library,
            open,
            load,
            execute,
            close,
        })
    }

    pub fn open_session(&self) -> Result<Session<'_>, String> {
        let mut handle = std::ptr::null_mut();
        let result = unsafe { (self.open)(&mut handle) };
        if result == (0x8007_0005_u32 as Hr) {
            return Err("PawnIO 拒绝访问。请确认现有 PawnIO 服务可用。".to_owned());
        }
        if result < 0 {
            return Err(format!(
                "打开 PawnIO 会话失败（HRESULT 0x{:08X}）。",
                result as u32
            ));
        }
        if handle.is_null() {
            return Err("打开 PawnIO 会话返回了空句柄。".to_owned());
        }
        Ok(Session {
            handle,
            close: self.close,
            _owner: PhantomData,
        })
    }

    pub fn load_module(&self, session: &Session<'_>, module: &[u8]) -> Result<(), String> {
        let result = unsafe { (self.load)(session.handle, module.as_ptr(), module.len()) };
        if result < 0 {
            return Err(format!(
                "加载 AMD SMBus 模块失败（HRESULT 0x{:08X}）。",
                result as u32
            ));
        }
        Ok(())
    }

    pub fn execute(
        &self,
        session: &Session<'_>,
        command: &str,
        input: &[u64],
        output: &mut [u64],
        operation: &str,
    ) -> Result<(), String> {
        let command =
            CString::new(command).map_err(|_| "PawnIO 命令包含无效的 NUL 字符。".to_owned())?;
        let mut returned = 0usize;
        let result = unsafe {
            (self.execute)(
                session.handle,
                command.as_ptr().cast::<u8>(),
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
                output.len(),
                &mut returned,
            )
        };
        ensure_execute_result(result, returned, output.len(), operation)
    }
}

impl Drop for PawnIo {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.library);
        }
    }
}

pub struct Session<'a> {
    handle: HANDLE,
    close: CloseFn,
    _owner: PhantomData<&'a PawnIo>,
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle);
        }
    }
}

unsafe fn load_symbol<T: Copy>(library: HMODULE, name: &str) -> Result<T, String> {
    let symbol = CString::new(name).expect("symbol name is static");
    let address: FARPROC = unsafe { GetProcAddress(library, symbol.as_ptr().cast::<u8>()) };
    let raw = address.ok_or_else(|| format!("PawnIO 缺少所需接口 {name}。"))?;
    if std::mem::size_of::<T>() != std::mem::size_of_val(&raw) {
        return Err(format!("PawnIO 接口 {name} 的函数签名不兼容。"));
    }
    Ok(unsafe { std::mem::transmute_copy::<_, T>(&raw) })
}

pub fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn ensure_execute_result(
    result: Hr,
    returned: usize,
    expected: usize,
    operation: &str,
) -> Result<(), String> {
    if result < 0 {
        return Err(format!(
            "{operation}失败（HRESULT 0x{:08X}）。",
            result as u32
        ));
    }
    if returned != expected {
        return Err(format!("{operation}返回了不完整的数据。"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::ensure_execute_result;

    #[test]
    fn execute_accepts_exact_output_count_and_rejects_other_counts() {
        assert!(ensure_execute_result(0, 3, 3, "核验控制器").is_ok());
        assert!(ensure_execute_result(0, 0, 0, "写入灯控寄存器").is_ok());
        assert_eq!(
            ensure_execute_result(0, 2, 3, "核验控制器").unwrap_err(),
            "核验控制器返回了不完整的数据。"
        );
        assert_eq!(
            ensure_execute_result(0, 4, 3, "核验控制器").unwrap_err(),
            "核验控制器返回了不完整的数据。"
        );
        assert_eq!(
            ensure_execute_result(0, 1, 0, "写入灯控寄存器").unwrap_err(),
            "写入灯控寄存器返回了不完整的数据。"
        );
    }

    #[test]
    fn execute_reports_negative_hresult_before_output_count() {
        assert_eq!(
            ensure_execute_result(-7, 0, 3, "核验控制器").unwrap_err(),
            "核验控制器失败（HRESULT 0xFFFFFFF9）。"
        );
    }
}
