//! One notification icon, independent of the lifetime of the main window.
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

const CALLBACK: u32 = WM_APP + 27;
const OPEN: usize = 1;
const EXIT: usize = 2;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Show,
    Exit,
}

struct Handler {
    notify: Box<dyn Fn(Action)>,
    taskbar_created: u32,
    icon: NOTIFYICONDATAW,
}

pub struct Tray {
    hwnd: HWND,
    // GWLP_USERDATA points to this fixed allocation until Drop clears the field.
    handler: Box<Handler>,
}

impl Tray {
    pub fn new(tooltip: &str, notify: impl Fn(Action) + 'static) -> Result<Self, String> {
        // A hidden top-level window receives TaskbarCreated after Explorer restarts.
        // No callback retains a reference to the caller or the main window.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = w!("BiostarLedControl.Rust.Tray");
            let wc = WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: Some(window_proc),
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(last_error("无法注册托盘窗口"));
            }
            let icon = LoadIconW(instance, 1_usize as _);
            if icon.is_null() {
                return Err(last_error("无法加载程序图标"));
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return Err(last_error("无法创建托盘窗口"));
            }
            let created = RegisterWindowMessageW(w!("TaskbarCreated"));
            if created != 0 {
                ChangeWindowMessageFilterEx(hwnd, created, MSGFLT_ALLOW, null_mut());
            }
            let mut tray = Self {
                hwnd,
                handler: Box::new(Handler {
                    notify: Box::new(notify),
                    taskbar_created: created,
                    icon: NOTIFYICONDATAW {
                        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                        hWnd: hwnd,
                        uID: 1,
                        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                        uCallbackMessage: CALLBACK,
                        hIcon: icon,
                        szTip: wide(tooltip),
                        ..Default::default()
                    },
                }),
            };
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&raw mut *tray.handler) as isize);
            if Shell_NotifyIconW(NIM_ADD, &tray.handler.icon) == 0 {
                // Explorer can be absent during logon. Retry without blocking the UI.
                SetTimer(hwnd, 1, 2000, None);
            }
            Ok(tray)
        }
    }

    pub fn warning(&self, message: &str) {
        let mut data = self.handler.icon;
        data.uFlags = NIF_INFO;
        data.szInfoTitle = wide("Biostar 灯控");
        data.dwInfoFlags = NIIF_WARNING;
        data.szInfo = wide(message);
        // Shell_NotifyIconW copies the data before returning.
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // Destroy the HWND on its creating thread before dropping the handler. LoadIconW
        // returned a shared icon that must not be destroyed by the application.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            Shell_NotifyIconW(NIM_DELETE, &self.handler.icon);
            DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Only the creating thread dispatches messages. During CreateWindow and destruction
    // the user data pointer is null. The callback only posts to the winit event loop.
    let handler = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Handler).as_ref() };
    if let Some(handler) = handler {
        if (msg == handler.taskbar_created && msg != 0) || (msg == WM_TIMER && wp == 1) {
            unsafe {
                if Shell_NotifyIconW(NIM_ADD, &handler.icon) != 0
                    || Shell_NotifyIconW(NIM_MODIFY, &handler.icon) != 0
                {
                    KillTimer(hwnd, 1);
                } else {
                    SetTimer(hwnd, 1, 2000, None);
                }
            }
            return 0;
        }
        if msg == CALLBACK && wp == 1 {
            match lp as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => (handler.notify)(Action::Show),
                WM_RBUTTONUP => {
                    if let Some(action) = popup(hwnd) {
                        (handler.notify)(action);
                    }
                }
                _ => {}
            }
            return 0;
        }
        if msg == WM_CLOSE {
            (handler.notify)(Action::Exit);
            return 0;
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn popup(hwnd: HWND) -> Option<Action> {
    // TrackPopupMenu returns a command id synchronously with TPM_RETURNCMD. The menu
    // may be released immediately after the call, including cancellation.
    unsafe {
        let mut point = POINT::default();
        if GetCursorPos(&mut point) == 0 {
            return None;
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        AppendMenuW(menu, MF_STRING, OPEN, w!("打开灯控"));
        AppendMenuW(menu, MF_STRING, EXIT, w!("退出"));
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match id as usize {
            OPEN => Some(Action::Show),
            EXIT => Some(Action::Exit),
            _ => None,
        }
    }
}

pub fn report(message: &str, error: bool) {
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, FILE_TYPE_PIPE, GetFileType};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
    let output = if error {
        STD_ERROR_HANDLE
    } else {
        STD_OUTPUT_HANDLE
    };
    if matches!(
        unsafe { GetFileType(GetStdHandle(output)) },
        FILE_TYPE_PIPE | FILE_TYPE_DISK
    ) {
        if error {
            eprintln!("{message}");
        } else {
            println!("{message}");
        }
        return;
    }
    let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
    let style = if error {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };
    // Modal dialog for startup errors when no usable winit window exists.
    unsafe {
        MessageBoxW(null_mut(), text.as_ptr(), w!("Biostar 灯控"), MB_OK | style);
    }
}

fn last_error(message: &str) -> String {
    format!("{message}（{}）。", std::io::Error::last_os_error())
}

fn wide<const N: usize>(s: &str) -> [u16; N] {
    let mut buf = [0; N];
    let mut used = 0;
    for ch in s.chars() {
        if used + ch.len_utf16() >= N || ch == '\0' {
            break;
        }
        used += ch.encode_utf16(&mut buf[used..]).len();
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tooltips_are_terminated_and_never_cut_a_surrogate_pair() {
        assert_eq!(wide::<3>("灯🚥"), [0x706f, 0, 0]);
        assert_eq!(wide::<4>("A\0B"), [65, 0, 0, 0]);
        assert_eq!(wide::<3>("ABC"), [65, 66, 0]);
    }
}
