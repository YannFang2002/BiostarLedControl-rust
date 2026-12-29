use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

pub const SMBUS_MUTEX_NAME: &str = "Global\\Access_SMBUS.HTP.Method";
const LOCK_TIMEOUT_MS: u32 = 2_000;

pub struct SmbusLock {
    handle: HANDLE,
    owned: bool,
}

impl SmbusLock {
    pub fn acquire() -> Result<Self, String> {
        let name = wide(SMBUS_MUTEX_NAME);
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(format!(
                "无法创建 SMBus 互斥锁（Windows 错误 {}）。",
                unsafe { GetLastError() }
            ));
        }

        let wait_result = unsafe { WaitForSingleObject(handle, LOCK_TIMEOUT_MS) };
        match wait_result {
            WAIT_OBJECT_0 => Ok(Self {
                handle,
                owned: true,
            }),
            WAIT_ABANDONED => {
                unsafe {
                    ReleaseMutex(handle);
                    CloseHandle(handle);
                }
                Err("上一个 SMBus 会话异常结束，请重新运行探测。".to_owned())
            }
            WAIT_TIMEOUT => {
                unsafe {
                    CloseHandle(handle);
                }
                Err("SMBus 正被其他程序占用，请稍后重试。".to_owned())
            }
            _ => {
                let code = unsafe { GetLastError() };
                unsafe {
                    CloseHandle(handle);
                }
                Err(format!("等待 SMBus 互斥锁失败（Windows 错误 {code}）。"))
            }
        }
    }
}

impl Drop for SmbusLock {
    fn drop(&mut self) {
        unsafe {
            if self.owned {
                ReleaseMutex(self.handle);
            }
            CloseHandle(self.handle);
        }
    }
}

fn wide(value: &str) -> Vec<u16> {
    OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
