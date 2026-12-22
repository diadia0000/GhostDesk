//! 全域快捷鍵：Ctrl+Shift+D / Q / U。

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_SHIFT,
};

pub const TOGGLE: i32 = 1;
pub const EXIT: i32 = 2;
pub const SHOW_UI: i32 = 3;

const BINDINGS: [(i32, u8); 3] = [(TOGGLE, b'D'), (EXIT, b'Q'), (SHOW_UI, b'U')];

/// 快捷鍵被其他程式占用時該鍵不會生效，其餘照常運作。
pub fn register(hwnd: HWND) {
    for (id, key) in BINDINGS {
        unsafe { RegisterHotKey(hwnd, id, MOD_CONTROL | MOD_SHIFT, key.into()) };
    }
}

pub fn unregister(hwnd: HWND) {
    for (id, _) in BINDINGS {
        unsafe { UnregisterHotKey(hwnd, id) };
    }
}
