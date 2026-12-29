use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, SetEvent, WaitForMultipleObjects,
};
use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;

const INFINITE: u32 = 0xFFFF_FFFF;
const PROTOTYPE_PREFIX: &str = r"Local\BiostarLedControl.Rust.Prototype";
const DESKTOP_MUTEX: &str = r"Global\BiostarLedControl.Desktop.ActiveController";

pub fn acquire_desktop(signal_existing: bool) -> Result<Acquire, String> {
    let sid = crate::current_user_sid()?;
    acquire_named(
        &Names {
            wake: format!(r"Local\BiostarLedControl.Desktop.Show.{sid}"),
            mutex: DESKTOP_MUTEX.to_owned(),
        },
        signal_existing,
    )
}

pub enum Acquire {
    Primary(SingleInstance),
    AlreadyRunning,
}

/// Owns the controller mutex and the wake event for one desktop process.
///
/// The wake event is created before the mutex, matching the old client, so a
/// second launch can signal an owner that has not started its listener yet.
pub struct SingleInstance {
    mutex: HANDLE,
    wake: HANDLE,
    stop: HANDLE,
    listener: Option<JoinHandle<()>>,
}

/// Acquires the prototype instance. The name is separate from the installed
/// C# client so a Rust prototype can never suppress the running production app.
pub fn acquire_prototype(signal_existing: bool) -> Result<Acquire, String> {
    let user = current_user_key()?;
    let names = Names {
        wake: format!(r"{PROTOTYPE_PREFIX}.Show.{user}"),
        mutex: format!(r"{PROTOTYPE_PREFIX}.ActiveController.{user}"),
    };
    acquire_named(&names, signal_existing)
}

impl SingleInstance {
    /// Starts the blocking Windows wait on a helper thread. Call after the
    /// window event loop proxy exists and only once for the primary instance.
    pub fn listen(&mut self, callback: impl Fn() + Send + 'static) -> Result<(), String> {
        if self.listener.is_some() {
            return Err("单实例唤醒监听已经启动。".to_owned());
        }
        let wake = handle_key(self.wake);
        let stop = handle_key(self.stop);
        let join = thread::Builder::new()
            .name("biostar-led-single-instance".to_owned())
            .spawn(move || {
                let handles = [wake as HANDLE, stop as HANDLE];
                loop {
                    let result =
                        unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                    if result == WAIT_OBJECT_0 {
                        callback();
                    } else {
                        break;
                    }
                }
            })
            .map_err(|error| format!("无法启动单实例监听（{error}）。"))?;
        self.listener = Some(join);
        Ok(())
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        if self.listener.is_some() {
            unsafe {
                SetEvent(self.stop);
            }
            if let Some(listener) = self.listener.take() {
                let _ = listener.join();
            }
        }
        unsafe {
            CloseHandle(self.stop);
            CloseHandle(self.wake);
            CloseHandle(self.mutex);
        }
    }
}

#[derive(Debug)]
struct Names {
    wake: String,
    mutex: String,
}

fn acquire_named(names: &Names, signal_existing: bool) -> Result<Acquire, String> {
    let wake_name = wide(&names.wake);
    let wake = unsafe { CreateEventW(std::ptr::null(), 0, 0, wake_name.as_ptr()) };
    if wake.is_null() {
        return Err(last_error("无法创建单实例唤醒事件"));
    }

    let wake_existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let mutex_name = wide(&names.mutex);
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
    if mutex.is_null() {
        let error = last_error("无法创建单实例互斥对象");
        unsafe {
            CloseHandle(wake);
        }
        return Err(error);
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let result = if signal_existing && !wake_existed {
            Err("另一登录会话或旧版灯控正在运行，请先从原托盘退出。".to_owned())
        } else if signal_existing && unsafe { SetEvent(wake) } == 0 {
            Err(last_error("无法唤醒已有的灯控窗口"))
        } else {
            Ok(Acquire::AlreadyRunning)
        };
        unsafe {
            CloseHandle(mutex);
            CloseHandle(wake);
        }
        return result;
    }

    let stop = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if stop.is_null() {
        let error = last_error("无法创建单实例停止事件");
        unsafe {
            CloseHandle(mutex);
            CloseHandle(wake);
        }
        return Err(error);
    }
    Ok(Acquire::Primary(SingleInstance {
        mutex,
        wake,
        stop,
        listener: None,
    }))
}

fn current_user_key() -> Result<String, String> {
    let mut buffer = [0_u16; 257];
    let mut length = buffer.len() as u32;
    if unsafe { GetUserNameW(buffer.as_mut_ptr(), &mut length) } == 0 {
        return Err(last_error("无法读取当前登录用户"));
    }
    let used = length.saturating_sub(1) as usize;
    let mut key = String::with_capacity(used * 4);
    for unit in &buffer[..used] {
        use std::fmt::Write;
        let _ = write!(key, "{unit:04X}");
    }
    if key.is_empty() {
        return Err("当前登录用户名为空，无法建立单实例作用域。".to_owned());
    }
    Ok(key)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error(action: &str) -> String {
    let code = unsafe { GetLastError() };
    format!("{action}（Windows 错误 {code}）。")
}

fn handle_key(handle: HANDLE) -> usize {
    handle as usize
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{Acquire, Names, acquire_named};

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    fn names(prefix: &str) -> Names {
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let base = format!(
            r"Local\BiostarLedControl.Rust.Test.{}.{}.{prefix}",
            std::process::id(),
            sequence
        );
        Names {
            wake: format!("{base}.Show"),
            mutex: format!("{base}.Active"),
        }
    }

    #[test]
    fn foreign_session_is_never_a_second_controller() {
        let mut names = names("foreign");
        let Acquire::Primary(_owner) = acquire_named(&names, false).unwrap() else {
            panic!()
        };
        names.wake.push_str(".another-user");
        assert!(acquire_named(&names, true).is_err());
        assert!(matches!(
            acquire_named(&names, false),
            Ok(Acquire::AlreadyRunning)
        ));
    }

    #[test]
    fn second_instance_wakes_first_and_drop_releases_mutex() {
        let names = names("wake");
        let Acquire::Primary(mut owner) = acquire_named(&names, false).expect("first instance")
        else {
            panic!("first instance unexpectedly found an owner");
        };
        let (sender, receiver) = mpsc::channel();
        owner
            .listen(move || {
                let _ = sender.send(());
            })
            .expect("listener");
        assert!(matches!(
            acquire_named(&names, true).expect("second instance"),
            Acquire::AlreadyRunning
        ));
        receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("second instance wakes the owner");
        drop(owner);
        assert!(matches!(
            acquire_named(&names, false).expect("reacquire"),
            Acquire::Primary(_)
        ));
    }

    #[test]
    fn startup_duplicate_is_silent_and_listener_can_only_be_started_once() {
        let names = names("silent");
        let Acquire::Primary(mut owner) = acquire_named(&names, false).expect("first instance")
        else {
            panic!("first instance unexpectedly found an owner");
        };
        let (sender, receiver) = mpsc::channel();
        owner
            .listen(move || {
                let _ = sender.send(());
            })
            .expect("listener");
        assert!(owner.listen(|| {}).is_err());
        assert!(matches!(
            acquire_named(&names, false).expect("silent duplicate"),
            Acquire::AlreadyRunning
        ));
        assert!(receiver.recv_timeout(Duration::from_millis(100)).is_err());
        assert!(matches!(
            acquire_named(&names, true).expect("visible duplicate"),
            Acquire::AlreadyRunning
        ));
        receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("explicit duplicate still wakes the owner");
    }
}
