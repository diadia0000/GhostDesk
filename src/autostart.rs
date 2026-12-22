//! 開機自動啟動（HKCU 的 Run 機碼）。

use std::ffi::{OsStr, OsString};
use std::ptr;

use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SAM_FLAGS, REG_SZ,
};

use crate::util::wide;

const RUN_KEY: PCWSTR = w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE_NAME: PCWSTR = w!("GhostDesk");

struct RunKey(HKEY);

impl RunKey {
    fn open(access: REG_SAM_FLAGS) -> Option<Self> {
        let mut key = ptr::null_mut();
        let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, access, &mut key) };
        (status == ERROR_SUCCESS).then_some(Self(key))
    }
}

impl Drop for RunKey {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

pub fn is_enabled() -> bool {
    let Some(key) = RunKey::open(KEY_QUERY_VALUE) else {
        return false;
    };
    let mut size = 0;
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            VALUE_NAME,
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut size,
        )
    };
    status == ERROR_SUCCESS && size > 0
}

/// 回傳是否成功寫入（或刪除）登錄值。
pub fn set_enabled(enable: bool) -> bool {
    let Some(key) = RunKey::open(KEY_SET_VALUE) else {
        return false;
    };
    let status = if enable {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let value = wide(run_command(exe.as_os_str()));
        unsafe {
            RegSetValueExW(
                key.0,
                VALUE_NAME,
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteValueW(key.0, VALUE_NAME) }
    };
    status == ERROR_SUCCESS
}

/// Run 機碼存的是命令列，路徑含空白時必須加引號。
fn run_command(exe: &OsStr) -> OsString {
    let mut command = OsString::from("\"");
    command.push(exe);
    command.push("\"");
    command
}

#[cfg(test)]
mod tests {
    use super::run_command;
    use std::ffi::OsStr;

    #[test]
    fn run_command_quotes_the_path() {
        assert_eq!(
            run_command(OsStr::new(r"C:\我的 程式\GhostDesk.exe")),
            r#""C:\我的 程式\GhostDesk.exe""#
        );
    }
}
