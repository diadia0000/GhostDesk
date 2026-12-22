//! 控制面板視窗、系統匣互動與主訊息迴圈。

use std::cell::{Cell, RefCell};
use std::mem;
use std::ptr;
use std::time::{Duration, Instant};

use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, RedrawWindow, PAINTSTRUCT, RDW_ALLCHILDREN,
    RDW_INVALIDATE,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Controls::{
    CheckDlgButton, InitCommonControlsEx, IsDlgButtonChecked, BST_CHECKED, BST_UNCHECKED,
    CDDS_PREERASE, CDDS_PREPAINT, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDRF_DODEFAULT,
    CDRF_SKIPDEFAULT, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, NMCUSTOMDRAW, NMHDR,
    NM_CUSTOMDRAW,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, VK_BACK, VK_CONTROL,
    VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::cli::Command;
use crate::config::Config;
use crate::desktop::{Desktop, Options};
use crate::gfx::{Area, GdiPlus, Image, Surface};
use crate::hotkeys::{Action, Hotkey};
use crate::monitor::SystemMonitor;
use crate::util::{module_handle, resource, wide, BACKGROUND_RESOURCE, ICON_RESOURCE};
use crate::view::{self, ControlState, Kind, Status, CONTROLS, FOCUS_MINUTES};
use crate::{autostart, hotkeys, tray};

pub const WINDOW_CLASS: PCWSTR = w!("GhostDeskApp");
const WM_TRAYICON: u32 = WM_USER + 1;
/// 由另一個 GhostDesk 行程送來，`wParam` 是 `Command` 的代碼。
pub const WM_REMOTE_COMMAND: u32 = WM_USER + 2;

/// 只出現在系統匣選單的命令；其餘與面板按鈕共用編號。
const ID_OPEN_PANEL: usize = 1005;
/// `IsDialogMessageW` 在按下 Esc 時送出的編號。
const ID_ESCAPE: usize = IDCANCEL as usize;

/// 追蹤游標；只在工作列隱藏時啟用。
const TIMER_CURSOR: usize = 1;
/// 更新資源顯示與專注倒數；只在面板開啟或專注進行中啟用。
const TIMER_CLOCK: usize = 2;
/// 等檔案總管準備好後重新尋找工作列。
const TIMER_SHELL: usize = 3;
const CURSOR_INTERVAL_MS: u32 = 100;
const CLOCK_INTERVAL_MS: u32 = 1000;
const SHELL_INTERVAL_MS: u32 = 1000;
const SHELL_ATTEMPTS: u32 = 30;

const WINDOW_STYLE: u32 =
    WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
/// COLORREF（0x00BBGGRR），與面板底色一致。
const CAPTION_COLOR: u32 = 0x0030_1514;

pub struct InitError;

/// 視窗程序只會拿到共享參考：選單與檔案對話框會跑自己的訊息迴圈並重入，
/// 所以可變狀態一律放在 `Cell` 裡，`RefCell` 的借用不跨越會重入的呼叫。
struct Panel {
    desktop: Desktop,
    config: RefCell<Config>,
    /// 各快捷鍵是否註冊成功。
    hotkeys_active: Cell<[bool; Action::ALL.len()]>,
    recording: Cell<Option<Action>>,
    focus_until: Cell<Option<Instant>>,
    /// 取代狀態列的錯誤訊息，下次操作時清除。
    notice: RefCell<Option<String>>,
    resources: RefCell<String>,
    /// 以下兩項只在面板開啟時存在，背景執行時不占記憶體。
    monitor: RefCell<Option<SystemMonitor>>,
    backdrop: RefCell<Option<Surface>>,
    dpi: Cell<u32>,
    shell_attempts: Cell<u32>,
    taskbar_created: u32,
}

/// 建立控制面板並執行訊息迴圈直到程式結束。
pub fn run(command: Option<Command>) -> Result<(), InitError> {
    let _gdiplus = GdiPlus::start();
    let config = Config::load();
    // 視窗透過指標存取 panel，因此它必須活得比訊息迴圈久。
    let panel = Panel {
        desktop: Desktop::new(desktop_options(&config)),
        config: RefCell::new(config),
        hotkeys_active: Cell::default(),
        recording: Cell::new(None),
        focus_until: Cell::new(None),
        notice: RefCell::default(),
        resources: RefCell::default(),
        monitor: RefCell::default(),
        backdrop: RefCell::default(),
        dpi: Cell::new(USER_DEFAULT_SCREEN_DPI),
        shell_attempts: Cell::new(0),
        taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
    };

    unsafe {
        let hwnd = create_window(&panel).ok_or(InitError)?;
        panel.register_hotkeys(hwnd);
        tray::add(hwnd, WM_TRAYICON, "GhostDesk");

        // 開機時可能比檔案總管早啟動，找不到就稍後再試。
        if !panel.desktop.refresh() {
            panel.schedule_shell_refresh(hwnd);
        }
        let hide_on_start = panel.config.borrow().hide_on_start;
        panel.set_hidden(
            hwnd,
            hide_on_start || matches!(command, Some(Command::Hide | Command::Toggle)),
        );
        if command == Some(Command::ShowGui) {
            show_and_focus(hwnd);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            if panel.record_key(hwnd, &msg) || IsDialogMessageW(hwnd, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

fn desktop_options(config: &Config) -> Options {
    Options {
        hide_icons: config.hide_icons,
        hide_taskbar: config.hide_taskbar,
        reveal_on_hover: config.reveal_on_hover,
    }
}

unsafe fn create_window(panel: &Panel) -> Option<HWND> {
    // 載入第 6 版通用控制項，按鈕才會送出 NM_CUSTOMDRAW。
    InitCommonControlsEx(&INITCOMMONCONTROLSEX {
        dwSize: mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_STANDARD_CLASSES,
    });

    let instance = module_handle();
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: WINDOW_CLASS,
        hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
        hIcon: LoadIconW(instance, resource(ICON_RESOURCE)),
        ..Default::default()
    };
    RegisterClassW(&class);

    let hwnd = CreateWindowExW(
        0,
        WINDOW_CLASS,
        w!("GhostDesk"),
        WINDOW_STYLE,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        view::CLIENT_WIDTH as i32,
        view::CLIENT_HEIGHT as i32,
        ptr::null_mut(),
        ptr::null_mut(),
        instance,
        ptr::from_ref(panel).cast(),
    );
    (!hwnd.is_null()).then_some(hwnd)
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    // SAFETY: 指標來自 `run` 裡的 panel，它活到訊息迴圈結束，且只以共享參考存取。
    let panel = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Panel).as_ref();
    match panel.and_then(|panel| panel.handle(hwnd, msg, wparam, lparam)) {
        Some(result) => result,
        None => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

impl Panel {
    /// 回傳 `None` 表示交給 `DefWindowProcW` 處理。
    unsafe fn handle(
        &self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        match msg {
            WM_CREATE => self.create(hwnd),
            WM_ERASEBKGND => return Some(1), // WM_PAINT 會畫滿整個視窗
            WM_PAINT => {
                self.paint(hwnd);
                return Some(0);
            }
            WM_NOTIFY => {
                let header = &*(lparam as *const NMHDR);
                if header.code == NM_CUSTOMDRAW {
                    return self.draw_control(&*(lparam as *const NMCUSTOMDRAW));
                }
            }
            WM_COMMAND => self.on_command(hwnd, wparam & 0xFFFF),
            WM_HOTKEY => match Action::from_id(wparam) {
                Some(Action::Toggle) => self.set_hidden(hwnd, !self.desktop.is_hidden()),
                Some(Action::OpenPanel) => show_and_focus(hwnd),
                Some(Action::Exit) => quit(hwnd),
                None => {}
            },
            WM_TIMER => match wparam {
                TIMER_CURSOR => self.desktop.track_cursor(),
                TIMER_CLOCK => self.on_clock(hwnd),
                TIMER_SHELL => self.on_shell_timer(hwnd),
                _ => {}
            },
            WM_REMOTE_COMMAND => match Command::from_code(wparam) {
                Some(Command::ShowGui) => show_and_focus(hwnd),
                Some(Command::Toggle) => self.set_hidden(hwnd, !self.desktop.is_hidden()),
                Some(Command::Hide) => self.set_hidden(hwnd, true),
                Some(Command::Show) => self.set_hidden(hwnd, false),
                Some(Command::Exit) => quit(hwnd),
                None => {}
            },
            WM_TRAYICON => match lparam as u32 {
                WM_LBUTTONDBLCLK if IsWindowVisible(hwnd) != 0 => {
                    ShowWindow(hwnd, SW_HIDE);
                }
                WM_LBUTTONDBLCLK => show_and_focus(hwnd),
                WM_RBUTTONUP => self.show_tray_menu(hwnd),
                _ => {}
            },
            WM_SHOWWINDOW => self.on_visibility(hwnd, wparam != 0),
            WM_ACTIVATE if wparam & 0xFFFF == WA_INACTIVE as usize => self.stop_recording(hwnd),
            WM_DPICHANGED => {
                let suggested = &*(lparam as *const RECT);
                self.dpi.set((wparam & 0xFFFF) as u32);
                SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                self.layout(hwnd);
                return Some(0);
            }
            // 工作列的位置與數量可能改變；稍等檔案總管調整完再重新尋找。
            WM_DISPLAYCHANGE => self.schedule_shell_refresh(hwnd),
            // 低 4 位元由系統保留，比對前必須遮掉。
            WM_SYSCOMMAND if wparam & 0xFFF0 == SC_MINIMIZE as usize => {
                ShowWindow(hwnd, SW_HIDE);
                return Some(0);
            }
            WM_DESTROY => {
                self.desktop.set_hidden(false);
                tray::remove(hwnd);
                hotkeys::unregister_all(hwnd);
                PostQuitMessage(0);
            }
            // 檔案總管重新啟動：系統匣圖示要重加，舊的工作列視窗代碼也都失效了。
            _ if msg == self.taskbar_created => {
                tray::add(hwnd, WM_TRAYICON, &self.tooltip());
                self.schedule_shell_refresh(hwnd);
            }
            _ => {}
        }
        None
    }

    // ---- 建立與版面 ----

    unsafe fn create(&self, hwnd: HWND) {
        // 舊版 Windows 不支援這些屬性時會失敗，忽略即可。
        for (attribute, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, 1u32),
            (DWMWA_CAPTION_COLOR, CAPTION_COLOR),
        ] {
            DwmSetWindowAttribute(hwnd, attribute as u32, ptr::from_ref(&value).cast(), 4);
        }

        for control in &CONTROLS {
            let style = match control.kind {
                Kind::Switch => BS_AUTOCHECKBOX,
                _ => BS_PUSHBUTTON,
            };
            let label = wide(control.label);
            CreateWindowExW(
                0,
                w!("BUTTON"),
                label.as_ptr(),
                WS_VISIBLE | WS_CHILD | WS_TABSTOP | style as u32,
                0,
                0,
                0,
                0,
                hwnd,
                control.id as HMENU,
                ptr::null_mut(),
                ptr::null(),
            );
        }
        self.sync_controls(hwnd);

        self.dpi.set(GetDpiForWindow(hwnd));
        let client = Area::new(0.0, 0.0, view::CLIENT_WIDTH, view::CLIENT_HEIGHT);
        let mut frame = client.to_pixels(self.scale());
        AdjustWindowRectExForDpi(&mut frame, WINDOW_STYLE, 0, 0, self.dpi.get());
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            0,
            0,
            frame.right - frame.left,
            frame.bottom - frame.top,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        self.layout(hwnd);
    }

    fn scale(&self) -> f32 {
        self.dpi.get() as f32 / USER_DEFAULT_SCREEN_DPI as f32
    }

    /// 依目前 DPI 擺放所有控制項。
    unsafe fn layout(&self, hwnd: HWND) {
        for control in &CONTROLS {
            let area = control.area.to_pixels(self.scale());
            MoveWindow(
                GetDlgItem(hwnd, control.id as i32),
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                0,
            );
        }
        self.invalidate_backdrop(hwnd);
    }

    /// 讓所有控制項的文字與狀態符合目前設定。
    unsafe fn sync_controls(&self, hwnd: HWND) {
        let config = self.config.borrow().clone();
        for (id, checked) in [
            (view::ID_HIDE_ICONS, config.hide_icons),
            (view::ID_HIDE_TASKBAR, config.hide_taskbar),
            (view::ID_REVEAL, config.reveal_on_hover),
            (view::ID_HIDE_ON_START, config.hide_on_start),
            (view::ID_AUTOSTART, autostart::is_enabled()),
        ] {
            let state = if checked { BST_CHECKED } else { BST_UNCHECKED };
            CheckDlgButton(hwnd, id as i32, state);
        }

        for action in Action::ALL {
            let id = view::ID_HOTKEY_FIRST + action as usize;
            let keys = if self.recording.get() == Some(action) {
                "Press new shortcut…".to_owned()
            } else {
                match config.hotkeys[action as usize] {
                    None => "Not set".to_owned(),
                    Some(hotkey) if self.hotkeys_active.get()[action as usize] => {
                        hotkey.to_string()
                    }
                    Some(hotkey) => format!("{hotkey} (in use)"),
                }
            };
            set_text(hwnd, id, &format!("{}\t{keys}", view::label(id)));
        }

        let toggle = if self.desktop.is_hidden() {
            "Show desktop"
        } else {
            "Hide desktop"
        };
        set_text(hwnd, view::ID_TOGGLE, toggle);

        let focusing = self.focus_until.get().is_some();
        for id in view::ID_FOCUS_FIRST..=view::ID_FOCUS_LAST {
            set_control_visible(hwnd, id, !focusing);
        }
        set_control_visible(hwnd, view::ID_FOCUS_STOP, focusing);

        InvalidateRect(hwnd, ptr::null(), 0);
    }

    // ---- 繪製 ----

    unsafe fn invalidate_backdrop(&self, hwnd: HWND) {
        self.backdrop.replace(None);
        RedrawWindow(
            hwnd,
            ptr::null(),
            ptr::null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN,
        );
    }

    /// 確保底圖存在後交給 `draw` 使用。
    fn with_backdrop<R>(&self, draw: impl FnOnce(&Surface) -> R) -> Option<R> {
        let mut backdrop = self.backdrop.borrow_mut();
        if backdrop.is_none() {
            let client = Area::new(0.0, 0.0, view::CLIENT_WIDTH, view::CLIENT_HEIGHT);
            let size = client.to_pixels(self.scale());
            let surface = Surface::new(size.right, size.bottom)?;
            let custom = self.config.borrow().background.clone();
            // 自訂圖片讀不到時退回內建圖片。
            let picture = custom
                .and_then(|path| Image::from_file(&path))
                .or_else(|| Image::from_resource(BACKGROUND_RESOURCE));
            view::draw_backdrop(&surface.canvas(self.scale()), picture.as_ref());
            *backdrop = Some(surface);
        }
        backdrop.as_ref().map(draw)
    }

    unsafe fn paint(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        self.with_backdrop(|backdrop| {
            let Some(buffer) = Surface::new(backdrop.width, backdrop.height) else {
                return;
            };
            buffer.copy_from(backdrop.dc(), 0, 0);
            let notice = self.notice.borrow();
            let focus = match self.focus_remaining() {
                Some(remaining) => format!("{} left", view::format_remaining(remaining)),
                None => "Focus session".to_owned(),
            };
            let status = Status {
                text: notice.as_deref().unwrap_or_else(|| self.status_text()),
                is_warning: notice.is_some(),
                resources: &self.resources.borrow(),
                focus: &focus,
            };
            view::draw_status(&buffer.canvas(self.scale()), &status);
            buffer.copy_to(hdc);
        });
        EndPaint(hwnd, &ps);
    }

    fn status_text(&self) -> &'static str {
        let options = desktop_options(&self.config.borrow());
        match (options.hide_icons, options.hide_taskbar) {
            (false, false) => "Nothing to hide. Turn on icons or taskbar below.",
            _ if !self.desktop.is_hidden() => "Your desktop is showing.",
            (true, true) => "Icons and taskbar are hidden.",
            (true, false) => "Icons are hidden.",
            (false, true) => "Taskbar is hidden.",
        }
    }

    /// 高對比等無佈景主題的情況不會收到這個通知，系統會自行畫標準按鈕。
    unsafe fn draw_control(&self, draw: &NMCUSTOMDRAW) -> Option<LRESULT> {
        if draw.dwDrawStage != CDDS_PREERASE && draw.dwDrawStage != CDDS_PREPAINT {
            return Some(CDRF_DODEFAULT as LRESULT);
        }
        let control = CONTROLS.iter().find(|c| c.id == draw.hdr.idFrom)?;
        let hwnd = draw.hdr.hwndFrom;
        let action = control.id.wrapping_sub(view::ID_HOTKEY_FIRST);
        // UISF_HIDEFOCUS：使用滑鼠操作時不顯示焦點框。
        let hide_focus = SendMessageW(hwnd, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS != 0;
        let state = ControlState {
            hot: draw.uItemState & CDIS_HOT != 0,
            pressed: draw.uItemState & CDIS_SELECTED != 0,
            focused: draw.uItemState & CDIS_FOCUS != 0 && !hide_focus,
            checked: control.kind == Kind::Switch
                && SendMessageW(hwnd, BM_GETCHECK, 0, 0) == BST_CHECKED as LRESULT,
            recording: self.recording.get().is_some_and(|a| a as usize == action),
        };
        let text = window_text(hwnd);

        let area = control.area.to_pixels(self.scale());
        let buffer = Surface::new(area.right - area.left, area.bottom - area.top)?;
        self.with_backdrop(|backdrop| buffer.copy_from(backdrop.dc(), area.left, area.top))?;
        view::draw_control(
            &buffer.canvas(self.scale()),
            control.kind,
            &text,
            control.area,
            state,
        );
        buffer.copy_to(draw.hdc);
        Some(CDRF_SKIPDEFAULT as LRESULT)
    }

    // ---- 操作 ----

    unsafe fn on_command(&self, hwnd: HWND, id: usize) {
        self.notice.replace(None);
        if self.recording.get().is_some() {
            self.stop_recording(hwnd);
        }
        let checked = |id: usize| IsDlgButtonChecked(hwnd, id as i32) == BST_CHECKED;
        match id {
            view::ID_TOGGLE => self.set_hidden(hwnd, !self.desktop.is_hidden()),
            view::ID_HIDE_ICONS => self.configure(hwnd, |c| c.hide_icons = checked(id)),
            view::ID_HIDE_TASKBAR => self.configure(hwnd, |c| c.hide_taskbar = checked(id)),
            view::ID_REVEAL => self.configure(hwnd, |c| c.reveal_on_hover = checked(id)),
            view::ID_HIDE_ON_START => self.configure(hwnd, |c| c.hide_on_start = checked(id)),
            view::ID_AUTOSTART => {
                if !autostart::set_enabled(checked(id)) {
                    self.warn(hwnd, "Couldn't change the Windows startup setting.");
                }
                self.sync_controls(hwnd);
            }
            view::ID_HOTKEY_FIRST..=view::ID_HOTKEY_LAST => {
                self.start_recording(hwnd, Action::ALL[id - view::ID_HOTKEY_FIRST]);
            }
            view::ID_FOCUS_FIRST..=view::ID_FOCUS_LAST => {
                self.start_focus(hwnd, FOCUS_MINUTES[id - view::ID_FOCUS_FIRST]);
            }
            view::ID_FOCUS_STOP => self.end_focus(hwnd),
            view::ID_BACKGROUND_BROWSE => {
                if let Some(path) = choose_background(hwnd) {
                    if Image::from_file(&path).is_some() {
                        self.configure(hwnd, |c| c.background = Some(path));
                        self.invalidate_backdrop(hwnd);
                    } else {
                        self.warn(hwnd, "That file isn't a picture GhostDesk can open.");
                    }
                }
            }
            view::ID_BACKGROUND_RESET => {
                self.configure(hwnd, |c| c.background = None);
                self.invalidate_backdrop(hwnd);
            }
            ID_OPEN_PANEL => show_and_focus(hwnd),
            ID_ESCAPE => {
                ShowWindow(hwnd, SW_HIDE);
            }
            view::ID_EXIT => quit(hwnd),
            _ => {}
        }
    }

    /// 修改設定、存檔並立即套用。
    unsafe fn configure(&self, hwnd: HWND, change: impl FnOnce(&mut Config)) {
        change(&mut self.config.borrow_mut());
        let config = self.config.borrow().clone();
        if config.save().is_err() {
            self.warn(
                hwnd,
                "Couldn't save settings. They'll reset when GhostDesk closes.",
            );
        }
        self.desktop.set_options(desktop_options(&config));
        self.after_desktop_change(hwnd);
    }

    unsafe fn set_hidden(&self, hwnd: HWND, hidden: bool) {
        self.desktop.set_hidden(hidden);
        self.after_desktop_change(hwnd);
    }

    unsafe fn after_desktop_change(&self, hwnd: HWND) {
        if self.desktop.needs_cursor_tracking() {
            SetTimer(hwnd, TIMER_CURSOR, CURSOR_INTERVAL_MS, None);
        } else {
            KillTimer(hwnd, TIMER_CURSOR);
        }
        tray::set_tooltip(hwnd, &self.tooltip());
        self.sync_controls(hwnd);
    }

    fn tooltip(&self) -> String {
        if let Some(remaining) = self.focus_remaining() {
            format!("GhostDesk: {} left", view::format_remaining(remaining))
        } else if self.desktop.is_hidden() {
            "GhostDesk: desktop hidden".to_owned()
        } else {
            "GhostDesk".to_owned()
        }
    }

    unsafe fn warn(&self, hwnd: HWND, message: &str) {
        self.notice.replace(Some(message.to_owned()));
        InvalidateRect(hwnd, ptr::null(), 0);
    }

    // ---- 專注時段 ----

    fn focus_remaining(&self) -> Option<Duration> {
        let until = self.focus_until.get()?;
        Some(until.saturating_duration_since(Instant::now()))
    }

    unsafe fn start_focus(&self, hwnd: HWND, minutes: u64) {
        let length = Duration::from_secs(minutes * 60);
        self.focus_until.set(Some(Instant::now() + length));
        self.set_hidden(hwnd, true);
        self.update_clock(hwnd);
        focus_control(hwnd, view::ID_FOCUS_STOP);
    }

    /// 結束專注時段並把桌面帶回來。
    unsafe fn end_focus(&self, hwnd: HWND) {
        if self.focus_until.take().is_some() {
            self.set_hidden(hwnd, false);
            self.update_clock(hwnd);
            focus_control(hwnd, view::ID_FOCUS_FIRST);
        }
    }

    // ---- 計時器 ----

    /// 沒有東西要更新時完全停掉計時器。
    unsafe fn update_clock(&self, hwnd: HWND) {
        if IsWindowVisible(hwnd) != 0 || self.focus_until.get().is_some() {
            SetTimer(hwnd, TIMER_CLOCK, CLOCK_INTERVAL_MS, None);
        } else {
            KillTimer(hwnd, TIMER_CLOCK);
        }
    }

    unsafe fn on_clock(&self, hwnd: HWND) {
        match self.focus_remaining() {
            Some(remaining) if remaining.is_zero() => {
                self.end_focus(hwnd);
                tray::notify(hwnd, "Focus session finished", "Your desktop is back.");
            }
            Some(_) => tray::set_tooltip(hwnd, &self.tooltip()),
            None => {}
        }
        if IsWindowVisible(hwnd) != 0 {
            if let Some(monitor) = &*self.monitor.borrow() {
                self.resources.replace(monitor.summary());
            }
            InvalidateRect(hwnd, ptr::null(), 0);
        }
    }

    unsafe fn on_visibility(&self, hwnd: HWND, visible: bool) {
        if visible {
            self.monitor.replace(Some(SystemMonitor::new()));
            SetTimer(hwnd, TIMER_CLOCK, CLOCK_INTERVAL_MS, None);
            // 焦點框只在使用鍵盤操作後才出現。
            let hide_focus = (UISF_HIDEFOCUS << 16 | UIS_SET) as WPARAM;
            SendMessageW(hwnd, WM_CHANGEUISTATE, hide_focus, 0);
        } else {
            self.stop_recording(hwnd);
            self.monitor.replace(None);
            self.resources.take();
            self.notice.replace(None);
            self.backdrop.replace(None);
            if self.focus_until.get().is_none() {
                KillTimer(hwnd, TIMER_CLOCK);
            }
        }
    }

    unsafe fn schedule_shell_refresh(&self, hwnd: HWND) {
        self.shell_attempts.set(0);
        SetTimer(hwnd, TIMER_SHELL, SHELL_INTERVAL_MS, None);
    }

    unsafe fn on_shell_timer(&self, hwnd: HWND) {
        let attempts = self.shell_attempts.get() + 1;
        self.shell_attempts.set(attempts);
        if self.desktop.refresh() || attempts >= SHELL_ATTEMPTS {
            KillTimer(hwnd, TIMER_SHELL);
        }
    }

    // ---- 快捷鍵 ----

    unsafe fn register_hotkeys(&self, hwnd: HWND) {
        hotkeys::unregister_all(hwnd);
        let wanted = self.config.borrow().hotkeys;
        self.hotkeys_active.set(Action::ALL.map(|action| {
            wanted[action as usize].is_some_and(|hotkey| hotkeys::register(hwnd, action, hotkey))
        }));
        self.sync_controls(hwnd);
    }

    unsafe fn start_recording(&self, hwnd: HWND, action: Action) {
        // 先取消註冊，否則現有的快捷鍵會被系統攔走而錄不到。
        hotkeys::unregister_all(hwnd);
        self.recording.set(Some(action));
        self.sync_controls(hwnd);
    }

    unsafe fn stop_recording(&self, hwnd: HWND) {
        if self.recording.take().is_some() {
            self.register_hotkeys(hwnd);
        }
    }

    /// 錄製快捷鍵時攔下鍵盤輸入；已處理的訊息回傳 `true`。
    unsafe fn record_key(&self, hwnd: HWND, msg: &MSG) -> bool {
        let Some(action) = self.recording.get() else {
            return false;
        };
        match msg.message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {}
            WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR => return true,
            _ => return false,
        }

        let key = msg.wParam as u16;
        if [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].contains(&key) {
            return true; // 等使用者按下主要按鍵
        }
        let held = |key: u16| GetKeyState(key.into()) < 0;
        let mut modifiers = 0;
        for (is_held, flag) in [
            (held(VK_CONTROL), MOD_CONTROL),
            (held(VK_MENU), MOD_ALT),
            (held(VK_SHIFT), MOD_SHIFT),
            (held(VK_LWIN) || held(VK_RWIN), MOD_WIN),
        ] {
            if is_held {
                modifiers |= flag;
            }
        }

        if key == VK_ESCAPE && modifiers == 0 {
            self.stop_recording(hwnd);
        } else if key == VK_BACK && modifiers == 0 {
            self.save_hotkey(hwnd, action, None);
        } else {
            match Hotkey::new(modifiers, key as u8) {
                Some(hotkey) => self.save_hotkey(hwnd, action, Some(hotkey)),
                None => self.warn(hwnd, "Use Ctrl, Alt or Win with a letter, number or F-key."),
            }
        }
        true
    }

    unsafe fn save_hotkey(&self, hwnd: HWND, action: Action, hotkey: Option<Hotkey>) {
        self.notice.replace(None);
        self.recording.set(None);

        let current = self.config.borrow().hotkeys;
        let duplicate = hotkey.is_some()
            && Action::ALL
                .into_iter()
                .any(|other| other != action && current[other as usize] == hotkey);
        // 此時所有快捷鍵都已取消註冊，可以直接試著註冊新的組合。
        let available =
            !duplicate && hotkey.is_none_or(|hotkey| hotkeys::register(hwnd, action, hotkey));

        if available {
            self.configure(hwnd, |config| config.hotkeys[action as usize] = hotkey);
        }
        self.register_hotkeys(hwnd);
        if let (false, Some(hotkey)) = (available, hotkey) {
            self.warn(
                hwnd,
                &format!("{hotkey} is already in use. Shortcut not changed."),
            );
        }
    }

    // ---- 系統匣選單 ----

    unsafe fn show_tray_menu(&self, hwnd: HWND) {
        let hotkeys = self.config.borrow().hotkeys;
        let with_hotkey = |label: &str, action: Action| match hotkeys[action as usize] {
            Some(hotkey) => format!("{label}\t{hotkey}"),
            None => label.to_owned(),
        };
        let toggle = if self.desktop.is_hidden() {
            "Show desktop"
        } else {
            "Hide desktop"
        };

        let menu = CreatePopupMenu();
        append(menu, view::ID_TOGGLE, &with_hotkey(toggle, Action::Toggle));
        match self.focus_remaining() {
            Some(remaining) => {
                let label = format!("Stop focus ({} left)", view::format_remaining(remaining));
                append(menu, view::ID_FOCUS_STOP, &label);
            }
            None => {
                let focus = CreatePopupMenu();
                for (index, minutes) in FOCUS_MINUTES.iter().enumerate() {
                    append(
                        focus,
                        view::ID_FOCUS_FIRST + index,
                        &format!("{minutes} minutes"),
                    );
                }
                // 子選單會隨主選單一起銷毀。
                AppendMenuW(menu, MF_POPUP, focus as usize, w!("Focus session"));
            }
        }
        append(
            menu,
            ID_OPEN_PANEL,
            &with_hotkey("Open panel", Action::OpenPanel),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        append(menu, view::ID_EXIT, &with_hotkey("Exit", Action::Exit));
        SetMenuDefaultItem(menu, ID_OPEN_PANEL as u32, 0);

        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        // 不先取得前景，點選單外側時選單不會關閉。
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON,
            cursor.x,
            cursor.y,
            0,
            hwnd,
            ptr::null(),
        );
        DestroyMenu(menu);
    }
}

unsafe fn append(menu: HMENU, id: usize, label: &str) {
    let label = wide(label);
    AppendMenuW(menu, MF_STRING, id, label.as_ptr());
}

unsafe fn set_text(hwnd: HWND, id: usize, text: &str) {
    let control = GetDlgItem(hwnd, id as i32);
    if window_text(control) != text {
        let text = wide(text);
        SetWindowTextW(control, text.as_ptr());
    }
    InvalidateRect(control, ptr::null(), 0);
}

unsafe fn window_text(hwnd: HWND) -> String {
    let mut buffer = [0u16; 128];
    let length = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

unsafe fn set_control_visible(hwnd: HWND, id: usize, visible: bool) {
    let command = if visible { SW_SHOWNA } else { SW_HIDE };
    ShowWindow(GetDlgItem(hwnd, id as i32), command);
}

/// 面板開著時才移動焦點，否則會搶走其他程式的焦點。
unsafe fn focus_control(hwnd: HWND, id: usize) {
    if IsWindowVisible(hwnd) != 0 && GetForegroundWindow() == hwnd {
        SetFocus(GetDlgItem(hwnd, id as i32));
    }
}

unsafe fn show_and_focus(hwnd: HWND) {
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

/// 清理工作集中在 `WM_DESTROY`，所有結束途徑都走同一條路。
unsafe fn quit(hwnd: HWND) {
    DestroyWindow(hwnd);
}

/// 讓使用者挑選背景圖；取消時回傳 `None`。
unsafe fn choose_background(owner: HWND) -> Option<String> {
    let mut path = vec![0u16; 1024];
    let mut dialog = OPENFILENAMEW {
        lStructSize: mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrFilter: w!("Pictures\0*.png;*.jpg;*.jpeg;*.bmp;*.gif\0All files\0*.*\0"),
        nFilterIndex: 1,
        Flags: OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut dialog) == 0 {
        return None;
    }
    let length = path.iter().position(|&unit| unit == 0)?;
    String::from_utf16(&path[..length]).ok()
}
