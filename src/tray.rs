//! 系統匣圖示與通知。

use std::mem;
use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{LoadIconW, IDI_APPLICATION};

use crate::util::{module_handle, resource, ICON_RESOURCE};

const ICON_ID: u32 = 1003;

/// 新增圖示；滑鼠事件會以 `callback_message` 送到 `hwnd`。
pub fn add(hwnd: HWND, callback_message: u32, tooltip: &str) {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = callback_message;
    copy_text(&mut data.szTip, tooltip);
    unsafe {
        data.hIcon = LoadIconW(module_handle(), resource(ICON_RESOURCE));
        if data.hIcon.is_null() {
            data.hIcon = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
        Shell_NotifyIconW(NIM_ADD, &data);
    }
}

pub fn set_tooltip(hwnd: HWND, tooltip: &str) {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_TIP;
    copy_text(&mut data.szTip, tooltip);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

pub fn notify(hwnd: HWND, title: &str, message: &str) {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_INFO;
    copy_text(&mut data.szInfoTitle, title);
    copy_text(&mut data.szInfo, message);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

pub fn remove(hwnd: HWND) {
    unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd)) };
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    }
}

/// 複製到固定長度的緩衝區，過長時截斷並保留結尾的 NUL。
fn copy_text(buffer: &mut [u16], text: &str) {
    buffer.fill(0);
    let capacity = buffer.len() - 1;
    for (slot, unit) in buffer[..capacity].iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
    }
}

#[cfg(test)]
mod tests {
    use super::copy_text;

    #[test]
    fn text_is_truncated_and_terminated() {
        let mut buffer = [0xFFFF; 4];
        copy_text(&mut buffer, "abcdef");
        assert_eq!(buffer, [97, 98, 99, 0]);
        copy_text(&mut buffer, "x");
        assert_eq!(buffer, [120, 0, 0, 0]);
    }
}
