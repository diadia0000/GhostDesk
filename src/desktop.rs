//! 桌面圖示與工作列的隱藏、還原，以及游標靠近邊緣時暫時叫出工作列。

use std::cell::{Cell, RefCell};
use std::mem;
use std::ptr;

use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowLongW,
    IsWindowVisible, ShowWindow, GWL_STYLE, SW_HIDE, SW_SHOWNA, WS_VISIBLE,
};

use crate::gfx::{contains, Surface};
use crate::slide::{self, Direction, Edge, Slider};
use crate::util::window_rect;

/// 隱藏時，游標離工作列停靠邊多近才會叫出工作列（實體像素）。
const TRIGGER_ZONE: i32 = 10;
/// 叫出後，游標離開工作列多遠才算離開。
const LEAVE_MARGIN: i32 = 8;
/// 游標連續幾次檢查都在外面才收回，避免稍微滑出就消失。
const LEAVE_CHECKS: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub hide_icons: bool,
    pub hide_taskbar: bool,
    pub reveal_on_hover: bool,
}

struct Taskbar {
    hwnd: HWND,
    /// 隱藏前的截圖，供滑入動畫使用。
    snapshot: RefCell<Option<Surface>>,
}

#[derive(Default)]
struct Shell {
    icons: Option<HWND>,
    taskbars: Vec<Taskbar>,
}

/// 狀態用 `Cell` 保存：Win32 呼叫可能重入視窗程序，不能持有獨占借用。
/// `shell` 只在 `refresh` 裡短暫地可變借用，期間不呼叫任何會重入的函式。
pub struct Desktop {
    shell: RefCell<Shell>,
    options: Cell<Options>,
    hidden: Cell<bool>,
    /// 桌面隱藏期間，工作列是否因游標靠近而暫時顯示。
    revealed: Cell<bool>,
    checks_outside: Cell<u32>,
}

impl Desktop {
    pub fn new(options: Options) -> Self {
        slide::register_class();
        Self {
            shell: RefCell::default(),
            options: Cell::new(options),
            hidden: Cell::new(false),
            revealed: Cell::new(false),
            checks_outside: Cell::new(0),
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden.get()
    }

    pub fn set_hidden(&self, hidden: bool) {
        self.hidden.set(hidden);
        self.revealed.set(false);
        self.apply();
    }

    pub fn set_options(&self, options: Options) {
        self.options.set(options);
        if !options.reveal_on_hover {
            self.revealed.set(false);
        }
        self.apply();
    }

    /// 是否需要定時呼叫 `track_cursor`。
    pub fn needs_cursor_tracking(&self) -> bool {
        let options = self.options.get();
        self.hidden.get() && options.hide_taskbar && options.reveal_on_hover
    }

    /// 重新尋找工作列與桌面圖示並套用目前狀態。
    ///
    /// 檔案總管重新啟動或螢幕配置改變後必須呼叫。全部找到時回傳 `true`。
    pub fn refresh(&self) -> bool {
        let mut found = Shell {
            icons: find_desktop_icons(),
            taskbars: find_taskbars(),
        };
        let complete = found.icons.is_some() && !found.taskbars.is_empty();
        {
            let mut shell = self.shell.borrow_mut();
            for taskbar in &mut found.taskbars {
                if let Some(old) = shell.taskbars.iter().find(|old| old.hwnd == taskbar.hwnd) {
                    taskbar.snapshot = RefCell::new(old.snapshot.take());
                }
            }
            *shell = found;
        }
        self.apply();
        complete
    }

    /// 讓每個視窗的顯示狀態符合目前設定。
    fn apply(&self) {
        let shell = self.shell.borrow();
        let options = self.options.get();
        let hidden = self.hidden.get();

        let hide_taskbars = hidden && options.hide_taskbar && !self.revealed.get();
        for taskbar in &shell.taskbars {
            if hide_taskbars {
                taskbar.hide();
            } else {
                show(taskbar.hwnd);
            }
            if !hidden {
                taskbar.snapshot.replace(None);
            }
        }

        if let Some(icons) = shell.icons {
            if hidden && options.hide_icons {
                unsafe { ShowWindow(icons, SW_HIDE) };
            } else if !icons_disabled_by_user() {
                show(icons);
            }
        }
    }

    /// 定時呼叫：游標移到停靠邊時滑出工作列，離開後收回。
    pub fn track_cursor(&self) {
        if !self.needs_cursor_tracking() {
            return;
        }
        let mut cursor = POINT::default();
        // 鎖定畫面或 UAC 提示出現時會失敗，維持原狀即可。
        if unsafe { GetCursorPos(&mut cursor) } == 0 {
            return;
        }

        let revealed = self.revealed.get();
        let inside = self.shell.borrow().taskbars.iter().any(|taskbar| {
            taskbar
                .placement()
                .is_some_and(|(rect, edge)| contains(&hot_zone(&rect, edge, revealed), cursor))
        });
        if inside {
            self.checks_outside.set(0);
            if !revealed {
                self.reveal();
            }
        } else if revealed {
            let checks = self.checks_outside.get() + 1;
            self.checks_outside.set(checks);
            if checks >= LEAVE_CHECKS && !is_shell_popup_open() {
                self.conceal();
            }
        }
    }

    fn reveal(&self) {
        let shell = self.shell.borrow();
        let snapshots: Vec<_> = shell.taskbars.iter().map(|t| t.snapshot.borrow()).collect();
        let sliders = make_sliders(&shell.taskbars, &snapshots, Direction::In);
        slide::play(&sliders, Direction::In);
        self.revealed.set(true);
        // 真正的工作列顯示後才移除截圖，避免閃爍。
        for taskbar in &shell.taskbars {
            show(taskbar.hwnd);
        }
    }

    fn conceal(&self) {
        let shell = self.shell.borrow();
        for taskbar in &shell.taskbars {
            taskbar.take_snapshot();
        }
        let snapshots: Vec<_> = shell.taskbars.iter().map(|t| t.snapshot.borrow()).collect();
        // 截圖先蓋上去，再隱藏底下真正的工作列。
        let sliders = make_sliders(&shell.taskbars, &snapshots, Direction::Out);
        for taskbar in &shell.taskbars {
            unsafe { ShowWindow(taskbar.hwnd, SW_HIDE) };
        }
        self.revealed.set(false);
        slide::play(&sliders, Direction::Out);
    }
}

fn make_sliders<'a>(
    taskbars: &[Taskbar],
    snapshots: &'a [std::cell::Ref<'_, Option<Surface>>],
    direction: Direction,
) -> Vec<Slider<'a>> {
    if !slide::animations_enabled() {
        return Vec::new();
    }
    taskbars
        .iter()
        .zip(snapshots)
        .filter_map(|(taskbar, snapshot)| {
            let (rect, edge) = taskbar.placement()?;
            Slider::new(snapshot.as_ref()?, rect, edge, direction)
        })
        .collect()
}

impl Taskbar {
    fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            snapshot: RefCell::new(None),
        }
    }

    fn hide(&self) {
        if is_shown(self.hwnd) {
            self.take_snapshot();
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    fn take_snapshot(&self) {
        let image = window_rect(self.hwnd).and_then(|rect| Surface::capture(&rect));
        self.snapshot.replace(image);
    }

    fn placement(&self) -> Option<(RECT, Edge)> {
        let rect = window_rect(self.hwnd)?;
        let mut info = MONITORINFO {
            cbSize: mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
        let ok = unsafe { GetMonitorInfoW(monitor, &mut info) } != 0;
        ok.then(|| (rect, Edge::of(&rect, &info.rcMonitor)))
    }
}

/// 不論目前有無 GhostDesk 在執行，把工作列與桌面圖示顯示回來。
pub fn rescue() {
    for taskbar in find_taskbars() {
        show(taskbar.hwnd);
    }
    if let Some(icons) = find_desktop_icons() {
        show(icons);
    }
}

/// 視窗本身的顯示旗標；`IsWindowVisible` 還會受父視窗影響。
fn is_shown(hwnd: HWND) -> bool {
    unsafe { GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE != 0 }
}

fn show(hwnd: HWND) {
    if !is_shown(hwnd) {
        unsafe { ShowWindow(hwnd, SW_SHOWNA) };
    }
}

fn find_taskbars() -> Vec<Taskbar> {
    let primary = find_window(ptr::null_mut(), ptr::null_mut(), w!("Shell_TrayWnd"));
    primary
        .into_iter()
        .chain(top_level_windows(w!("Shell_SecondaryTrayWnd")))
        .map(Taskbar::new)
        .collect()
}

/// 桌面圖示通常在 Progman 底下；使用動態桌布或幻燈片時會移到某個 WorkerW。
fn find_desktop_icons() -> Option<HWND> {
    top_level_windows(w!("Progman"))
        .chain(top_level_windows(w!("WorkerW")))
        .find_map(|host| find_window(host, ptr::null_mut(), w!("SHELLDLL_DefView")))
        .and_then(|view| find_window(view, ptr::null_mut(), w!("SysListView32")))
}

fn top_level_windows(class: PCWSTR) -> impl Iterator<Item = HWND> {
    let next = move |previous| find_window(ptr::null_mut(), previous, class);
    std::iter::successors(next(ptr::null_mut()), move |&previous| next(previous))
}

fn find_window(parent: HWND, after: HWND, class: PCWSTR) -> Option<HWND> {
    let hwnd = unsafe { FindWindowExW(parent, after, class, ptr::null()) };
    (!hwnd.is_null()).then_some(hwnd)
}

/// 使用者是否自己關閉了「顯示桌面圖示」；是的話還原時不應打開。
fn icons_disabled_by_user() -> bool {
    let mut value = 0u32;
    let mut size = mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
            w!("HideIcons"),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            ptr::from_mut(&mut value).cast(),
            &mut size,
        )
    };
    status == ERROR_SUCCESS && value != 0
}

/// 「顯示隱藏的圖示」、開始功能表等開著時，不可收回工作列。
fn is_shell_popup_open() -> bool {
    let overflow_classes = [
        w!("NotifyIconOverflowWindow"),            // Windows 10
        w!("TopLevelWindowForOverflowXamlIsland"), // Windows 11
    ];
    let overflow_open = overflow_classes.into_iter().any(|class| unsafe {
        let hwnd = FindWindowW(class, ptr::null());
        !hwnd.is_null() && IsWindowVisible(hwnd) != 0
    });
    overflow_open || foreground_class() == "Windows.UI.Core.CoreWindow"
}

fn foreground_class() -> String {
    let mut name = [0u16; 64];
    let length = unsafe { GetClassNameW(GetForegroundWindow(), name.as_mut_ptr(), 64) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

/// 叫出前只看停靠邊的細長區域；叫出後整個工作列都算在內。
fn hot_zone(taskbar: &RECT, edge: Edge, revealed: bool) -> RECT {
    let mut zone = *taskbar;
    if revealed {
        zone.left -= LEAVE_MARGIN;
        zone.top -= LEAVE_MARGIN;
        zone.right += LEAVE_MARGIN;
        zone.bottom += LEAVE_MARGIN;
        return zone;
    }
    match edge {
        Edge::Top => zone.bottom = zone.top + TRIGGER_ZONE,
        Edge::Bottom => zone.top = zone.bottom - TRIGGER_ZONE,
        Edge::Left => zone.right = zone.left + TRIGGER_ZONE,
        Edge::Right => zone.left = zone.right - TRIGGER_ZONE,
    }
    zone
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

    fn hits(edge: Edge, revealed: bool, x: i32, y: i32) -> bool {
        contains(&hot_zone(&TASKBAR, edge, revealed), POINT { x, y })
    }

    #[test]
    fn only_the_screen_edge_triggers_while_hidden() {
        assert!(!hits(Edge::Bottom, false, 100, 1069));
        assert!(hits(Edge::Bottom, false, 100, 1070));
        assert!(hits(Edge::Bottom, false, 1919, 1079));
        assert!(
            !hits(Edge::Bottom, false, 1920, 1079),
            "belongs to the next monitor"
        );
    }

    #[test]
    fn whole_taskbar_keeps_it_open_once_revealed() {
        assert!(hits(Edge::Bottom, true, 100, 1041));
        assert!(hits(Edge::Bottom, true, 100, 1032));
        assert!(!hits(Edge::Bottom, true, 100, 1031));
    }

    #[test]
    fn top_taskbar_triggers_at_the_top() {
        assert!(hits(Edge::Top, false, 100, 1040));
        assert!(!hits(Edge::Top, false, 100, 1050));
    }
}
