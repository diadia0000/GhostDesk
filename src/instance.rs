//! 單一實例檢查。

use std::ptr;

use windows_sys::core::w;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

use crate::panel::{WINDOW_CLASS, WM_SHOW_EXISTING};

pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// 已有另一個實例在執行時回傳 `None`；若 `show_gui` 為真，會順便請它顯示控制面板。
pub fn acquire(show_gui: bool) -> Option<InstanceGuard> {
    unsafe {
        let mutex = CreateMutexW(ptr::null(), 1, w!("Global\\GhostDesk_SingleInstance_Mutex"));
        // 必須緊接在 CreateMutexW 之後讀取。
        let already_exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let guard = InstanceGuard(mutex);

        if already_exists {
            let existing = FindWindowW(WINDOW_CLASS, ptr::null());
            if !existing.is_null() {
                if show_gui {
                    PostMessageW(existing, WM_SHOW_EXISTING, 0, 0);
                }
                return None;
            }
        }
        Some(guard)
    }
}
