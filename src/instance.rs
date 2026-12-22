//! 單一實例檢查與轉送命令。

use std::ptr;

use windows_sys::core::w;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, PostMessageW, ASFW_ANY,
};

use crate::cli::Command;
use crate::panel::{WINDOW_CLASS, WM_REMOTE_COMMAND};

pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// 已有另一個實例在執行時，把 `command` 轉交給它並回傳 `None`。
pub fn acquire(command: Option<Command>) -> Option<InstanceGuard> {
    unsafe {
        let mutex = CreateMutexW(ptr::null(), 1, w!("Global\\GhostDesk_SingleInstance_Mutex"));
        // 必須緊接在 CreateMutexW 之後讀取。
        let already_exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let guard = InstanceGuard(mutex);

        if already_exists {
            let existing = FindWindowW(WINDOW_CLASS, ptr::null());
            if !existing.is_null() {
                if let Some(command) = command {
                    // 讓現有實例有權把面板帶到最前面。
                    AllowSetForegroundWindow(ASFW_ANY);
                    PostMessageW(existing, WM_REMOTE_COMMAND, command.code(), 0);
                }
                return None;
            }
        }
        Some(guard)
    }
}
