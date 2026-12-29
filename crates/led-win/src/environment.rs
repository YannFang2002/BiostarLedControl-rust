use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{addr_of_mut, null_mut};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, LookupAccountNameW, PSID, SECURITY_MAX_SID_SIZE, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Fonts, FOLDERID_LocalAppData, FOLDERID_ProgramFiles, SHGetKnownFolderPath,
};
use windows_sys::core::GUID;

use crate::controller::process_token;

pub fn program_files() -> Result<PathBuf, String> {
    known_folder(&FOLDERID_ProgramFiles, "Program Files")
}

pub fn local_app_data() -> Result<PathBuf, String> {
    known_folder(&FOLDERID_LocalAppData, "本地应用数据")
}

/// Lazy, read-only system font. egui clones an owned Vec when parsing a font,
/// which would allocate two complete copies of the 19 MiB CJK collection.
pub fn system_chinese_font() -> Option<&'static [u8]> {
    use std::fs::{File, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::OnceLock;
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};

    static FONT: OnceLock<Option<(memmap2::Mmap, File)>> = OnceLock::new();
    let (map, _) = FONT
        .get_or_init(|| {
            let dir = known_folder(&FOLDERID_Fonts, "Windows Fonts").ok()?;
            [
                "msyh.ttc",
                "msyh.ttf",
                "simhei.ttf",
                "simsun.ttc",
                "msjh.ttc",
            ]
            .iter()
            .find_map(|name| {
                let file = OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
                    .open(dir.join(name))
                    .ok()?;
                // SAFETY: the Windows system font is opened without write sharing.
                // Keep the denying file handle and read-only view together for the
                // lifetime of every FontRef. Replacement does not change this view.
                let view = unsafe { memmap2::Mmap::map(&file) }.ok()?;
                Some((view, file))
            })
        })
        .as_ref()?;
    Some(map)
}

fn known_folder(id: &GUID, name: &str) -> Result<PathBuf, String> {
    // Use the shell's current-user folder, independent of environment overrides in a launcher.
    let mut path = null_mut();
    let result = unsafe { SHGetKnownFolderPath(id, 0, null_mut(), &mut path) };
    let folder = if result >= 0 && !path.is_null() {
        // The shell allocates a NUL-terminated UTF-16 string with the COM task allocator.
        let owned = PathBuf::from(unsafe { read_string(path) });
        owned.is_absolute().then_some(owned)
    } else {
        None
    };
    unsafe {
        CoTaskMemFree(path.cast());
    }
    folder.ok_or_else(|| format!("无法定位 {name} 目录（HRESULT 0x{result:08X}）。"))
}

// SAFETY: caller provides a live, NUL-terminated string from a successful Win32 call.
unsafe fn read_string(ptr: *const u16) -> OsString {
    let mut len = 0;
    while unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    OsString::from_wide(unsafe { std::slice::from_raw_parts(ptr, len) })
}

pub fn current_user_sid() -> Result<String, String> {
    // TOKEN_USER owns a pointer into the trailing SID. Keep both aligned and in place
    // until the conversion has copied the SID to its separately allocated string.
    #[repr(C)]
    struct Buffer {
        token: TOKEN_USER,
        _sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    let token = process_token()?;
    let mut buffer = Buffer {
        token: TOKEN_USER::default(),
        _sid: [0; SECURITY_MAX_SID_SIZE as usize],
    };
    let mut size = 0;
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            addr_of_mut!(buffer).cast(),
            size_of::<Buffer>() as u32,
            &mut size,
        )
    } == 0
        || size < size_of::<TOKEN_USER>() as u32
    {
        return Err(format!(
            "无法读取当前用户标识（{}）。",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: the SID points into the still-live token buffer above.
    unsafe { sid_string(buffer.token.User.Sid) }
}

// The scheduler may resolve a SID to DOMAIN\user or user when exporting XML.
pub(crate) fn account_matches(account: &str, sid: &str) -> bool {
    if account.starts_with("S-1-") {
        return account == sid;
    }
    if account.is_empty() || account.contains('\0') {
        return false;
    }
    let account: Vec<_> = account.encode_utf16().chain([0]).collect();
    let mut buffer = [0_u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(4)];
    let mut bytes = size_of_val(&buffer) as u32;
    let mut domain = [0_u16; 256];
    let mut chars = domain.len() as u32;
    let mut kind = 0;
    // Both buffers are fixed-size outputs. An unknown or oversized account fails closed.
    unsafe {
        LookupAccountNameW(
            std::ptr::null(),
            account.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
            domain.as_mut_ptr(),
            &mut chars,
            &mut kind,
        ) != 0
            && sid_string(buffer.as_mut_ptr().cast()).is_ok_and(|value| value == sid)
    }
}

// SAFETY: sid must remain valid during ConvertSidToStringSidW.
unsafe fn sid_string(sid: PSID) -> Result<String, String> {
    let mut text = null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 || text.is_null() {
        return Err(format!(
            "无法转换当前用户标识（{}）。",
            std::io::Error::last_os_error()
        ));
    }
    let owned = unsafe { read_string(text) };
    unsafe {
        LocalFree(text.cast());
    }
    owned
        .into_string()
        .map_err(|_| "当前用户 SID 格式错误。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_folder_are_stable_without_opening_user_files() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-") && sid == current_user_sid().unwrap());
        assert!(local_app_data().unwrap().is_absolute());
    }
}
