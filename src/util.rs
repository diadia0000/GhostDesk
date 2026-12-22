//! 各模組共用的 Win32 小工具。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, RECT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

/// `resources/app.rc` 裡的資源編號。
pub const ICON_RESOURCE: u16 = 101;
pub const BACKGROUND_RESOURCE: u16 = 102;

/// 等同 `MAKEINTRESOURCEW`。
pub fn resource(id: u16) -> PCWSTR {
    id as usize as PCWSTR
}

/// 轉成以 NUL 結尾的 UTF-16 字串。
pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

pub fn module_handle() -> HINSTANCE {
    unsafe { GetModuleHandleW(ptr::null()) }
}

pub fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then_some(rect)
}
