//! 桌面圖示與工作列的隱藏、還原與滑動動畫。

use std::cell::Cell;
use std::ptr;
use std::thread;
use std::time::Duration;

use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, FindWindowW, GetCursorPos,
    GetDesktopWindow, GetWindowLongW, IsWindowVisible, RegisterClassW, SetLayeredWindowAttributes,
    SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE,
    SW_HIDE, SW_SHOW, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOPMOST, WS_POPUP,
};

use crate::util::{module_handle, window_rect};

const MAX_TASKBARS: usize = 4;
const PLACEHOLDER_CLASS: PCWSTR = w!("GhostDesk_FakeTaskbar");

const ANIMATION_STEPS: i32 = 8;
const ANIMATION_FRAME: Duration = Duration::from_millis(12);

/// 游標離螢幕底部多近才會叫出工作列。
const BOTTOM_ZONE: i32 = 10;
/// 工作列上緣往外延伸的觸發範圍。
const TASKBAR_MARGIN: i32 = 5;

struct Taskbar {
    hwnd: HWND,
    /// 桌面隱藏期間，工作列是否因游標靠近而暫時顯示。
    revealed: Cell<bool>,
    /// 防止動畫途中重入。
    animating: Cell<bool>,
}

/// 狀態用 `Cell` 保存：Win32 呼叫可能重入視窗程序，不能持有獨占借用。
pub struct Desktop {
    icons: HWND,
    taskbars: Vec<Taskbar>,
    hidden: Cell<bool>,
    /// 上次檢查時游標是否在觸發區。
    cursor_in_zone: Cell<bool>,
}

impl Desktop {
    /// 找不到主工作列或桌面圖示時回傳 `None`。
    pub fn find() -> Option<Self> {
        let primary = unsafe { FindWindowW(w!("Shell_TrayWnd"), ptr::null()) };
        if primary.is_null() {
            return None;
        }
        let icons = find_desktop_icons()?;

        let mut taskbars = vec![Taskbar::new(primary)];
        let mut previous = ptr::null_mut();
        while taskbars.len() < MAX_TASKBARS {
            match find_child(ptr::null_mut(), previous, w!("Shell_SecondaryTrayWnd")) {
                Some(hwnd) => {
                    taskbars.push(Taskbar::new(hwnd));
                    previous = hwnd;
                }
                None => break,
            }
        }

        register_placeholder_class();
        Some(Self {
            icons,
            taskbars,
            hidden: Cell::new(false),
            cursor_in_zone: Cell::new(false),
        })
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden.get()
    }

    pub fn toggle(&self) {
        let hide = !self.hidden.get();
        self.set_windows_visible(!hide);
        self.hidden.set(hide);
    }

    /// 結束程式前呼叫，確保桌面回到原狀；已顯示時不做任何事。
    pub fn restore(&self) {
        if !self.hidden.get() {
            return;
        }
        self.set_windows_visible(true);
        for taskbar in &self.taskbars {
            unsafe {
                let style = GetWindowLongW(taskbar.hwnd, GWL_EXSTYLE);
                SetWindowLongW(taskbar.hwnd, GWL_EXSTYLE, style & !(WS_EX_LAYERED as i32));
            }
        }
        self.hidden.set(false);
    }

    fn set_windows_visible(&self, visible: bool) {
        let command = if visible { SW_SHOW } else { SW_HIDE };
        for taskbar in &self.taskbars {
            unsafe { ShowWindow(taskbar.hwnd, command) };
            taskbar.revealed.set(false);
        }
        unsafe { ShowWindow(self.icons, command) };
    }

    /// 定時呼叫：游標移到螢幕底部時滑出工作列，離開後收回。
    pub fn track_cursor(&self) {
        if !self.hidden.get() {
            self.cursor_in_zone.set(false);
            return;
        }

        let in_zone = self.is_cursor_in_zone();
        if in_zone && !self.cursor_in_zone.get() {
            self.reveal_taskbars();
            self.cursor_in_zone.set(true);
        } else if !in_zone && self.cursor_in_zone.get() && !is_tray_overflow_open() {
            self.conceal_taskbars();
            self.cursor_in_zone.set(false);
        }
    }

    fn is_cursor_in_zone(&self) -> bool {
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) } == 0 {
            return false;
        }
        let Some(screen) = window_rect(unsafe { GetDesktopWindow() }) else {
            return false;
        };
        is_near_bottom(cursor, screen.bottom)
            && self
                .taskbars
                .iter()
                .filter_map(|taskbar| window_rect(taskbar.hwnd))
                .any(|rect| is_over_taskbar(cursor, &rect))
    }

    fn reveal_taskbars(&self) {
        if self.taskbars.iter().any(|t| t.revealed.get()) {
            return;
        }
        for taskbar in &self.taskbars {
            taskbar.reveal();
        }
    }

    fn conceal_taskbars(&self) {
        for taskbar in &self.taskbars {
            taskbar.conceal();
        }
    }
}

impl Taskbar {
    fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            revealed: Cell::new(false),
            animating: Cell::new(false),
        }
    }

    /// 佔位視窗由下往上滑入，結束後換成真正的工作列。
    fn reveal(&self) {
        if self.revealed.get() || self.animating.replace(true) {
            return;
        }
        if let Some(rect) = window_rect(self.hwnd) {
            let placeholder = Placeholder::show(&rect, rect.bottom);
            placeholder.slide(&rect, rect.bottom, rect.top);
        }
        unsafe { ShowWindow(self.hwnd, SW_SHOW) };
        self.revealed.set(true);
        self.animating.set(false);
    }

    /// 先以佔位視窗蓋住並隱藏真正的工作列，再往下滑出。
    fn conceal(&self) {
        if !self.revealed.get() || self.animating.replace(true) {
            return;
        }
        let rect = window_rect(self.hwnd);
        let placeholder = rect.map(|rect| (Placeholder::show(&rect, rect.top), rect));
        unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        if let Some((placeholder, rect)) = placeholder {
            placeholder.slide(&rect, rect.top, rect.bottom);
        }
        self.revealed.set(false);
        self.animating.set(false);
    }
}

/// 動畫期間代替工作列滑動的空白視窗，離開作用域時銷毀。
struct Placeholder(HWND);

impl Placeholder {
    fn show(rect: &RECT, top: i32) -> Self {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST,
                PLACEHOLDER_CLASS,
                ptr::null(),
                WS_POPUP,
                rect.left,
                top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                ptr::null_mut(),
                ptr::null_mut(),
                module_handle(),
                ptr::null(),
            );
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            ShowWindow(hwnd, SW_SHOW);
            Self(hwnd)
        }
    }

    fn slide(&self, rect: &RECT, from: i32, to: i32) {
        for step in 0..=ANIMATION_STEPS {
            unsafe {
                SetWindowPos(
                    self.0,
                    HWND_TOPMOST,
                    rect.left,
                    slide_position(from, to, step),
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOACTIVATE,
                );
            }
            thread::sleep(ANIMATION_FRAME);
        }
    }
}

impl Drop for Placeholder {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

fn register_placeholder_class() {
    let class = WNDCLASSW {
        lpfnWndProc: Some(DefWindowProcW),
        hInstance: module_handle(),
        lpszClassName: PLACEHOLDER_CLASS,
        hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
}

fn find_desktop_icons() -> Option<HWND> {
    let progman = unsafe { FindWindowW(w!("Progman"), ptr::null()) };
    if progman.is_null() {
        return None; // 傳入空的父視窗會變成搜尋所有頂層視窗
    }
    let view = find_child(progman, ptr::null_mut(), w!("SHELLDLL_DefView"))?;
    find_child(view, ptr::null_mut(), w!("SysListView32"))
}

fn find_child(parent: HWND, after: HWND, class: PCWSTR) -> Option<HWND> {
    let hwnd = unsafe { FindWindowExW(parent, after, class, ptr::null()) };
    (!hwnd.is_null()).then_some(hwnd)
}

/// 系統匣的「顯示隱藏的圖示」彈出視窗開著時，不可收回工作列。
fn is_tray_overflow_open() -> bool {
    unsafe {
        let hwnd = FindWindowW(w!("NotifyIconOverflowWindow"), ptr::null());
        !hwnd.is_null() && IsWindowVisible(hwnd) != 0
    }
}

fn is_near_bottom(cursor: POINT, screen_bottom: i32) -> bool {
    cursor.y >= screen_bottom - BOTTOM_ZONE
}

fn is_over_taskbar(cursor: POINT, taskbar: &RECT) -> bool {
    cursor.y >= taskbar.top - TASKBAR_MARGIN && (taskbar.left..=taskbar.right).contains(&cursor.x)
}

fn slide_position(from: i32, to: i32, step: i32) -> i32 {
    from + (to - from) * step / ANIMATION_STEPS
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASKBAR: RECT = RECT {
        left: 0,
        top: 1040,
        right: 1920,
        bottom: 1080,
    };

    fn at(x: i32, y: i32) -> POINT {
        POINT { x, y }
    }

    #[test]
    fn bottom_zone_is_ten_pixels() {
        assert!(!is_near_bottom(at(0, 1069), 1080));
        assert!(is_near_bottom(at(0, 1070), 1080));
        assert!(is_near_bottom(at(0, 1079), 1080));
    }

    #[test]
    fn taskbar_zone_includes_margin_above() {
        assert!(!is_over_taskbar(at(100, 1034), &TASKBAR));
        assert!(is_over_taskbar(at(100, 1035), &TASKBAR));
        assert!(is_over_taskbar(at(100, 1079), &TASKBAR));
    }

    #[test]
    fn taskbar_zone_is_limited_to_its_monitor() {
        assert!(!is_over_taskbar(at(-1, 1079), &TASKBAR));
        assert!(is_over_taskbar(at(1920, 1079), &TASKBAR));
        assert!(!is_over_taskbar(at(1921, 1079), &TASKBAR));
    }

    #[test]
    fn slide_starts_and_ends_exactly_on_target() {
        assert_eq!(slide_position(1080, 1040, 0), 1080);
        assert_eq!(slide_position(1080, 1040, 4), 1060);
        assert_eq!(slide_position(1080, 1040, ANIMATION_STEPS), 1040);
        assert_eq!(slide_position(1033, 1080, ANIMATION_STEPS), 1080);
    }
}
