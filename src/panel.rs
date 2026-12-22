//! 控制面板視窗與主訊息迴圈。

use std::cell::Cell;
use std::mem;
use std::ptr;

use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Controls::{
    CheckDlgButton, IsDlgButtonChecked, BST_CHECKED, BST_UNCHECKED,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::background::Background;
use crate::desktop::Desktop;
use crate::monitor::SystemMonitor;
use crate::util::{module_handle, resource, wide, ICON_RESOURCE};
use crate::{autostart, hotkeys, tray};

pub const WINDOW_CLASS: PCWSTR = w!("GhostDeskApp");
/// 第二個實例以 `--show-gui` 啟動時，送給現有實例的訊息。
pub const WM_SHOW_EXISTING: u32 = WM_USER + 2;
const WM_TRAYICON: u32 = WM_USER + 1;

const ID_TOGGLE: usize = 1001;
const ID_EXIT: usize = 1002;
const ID_AUTOSTART: usize = 1003;
const ID_SHOW_UI: usize = 1005;
const ID_BACKGROUND_BROWSE: usize = 1006;

const TIMER_ID: usize = 1;
const TIMER_INTERVAL_MS: u32 = 500;
/// 每 4 次計時（2 秒）才更新一次資源顯示，節省 CPU。
const TICKS_PER_RESOURCE_UPDATE: u32 = 4;

pub struct InitError;

/// 視窗程序只會拿到共享參考：選單與檔案對話框會跑自己的訊息迴圈並重入，
/// 所以可變狀態一律放在 `Cell` 裡。
struct Panel {
    desktop: Desktop,
    monitor: SystemMonitor,
    background: Background,
    resource_label: Cell<HWND>,
    ticks: Cell<u32>,
}

/// 建立控制面板、隱藏桌面，並執行訊息迴圈直到程式結束。
pub fn run(show_gui: bool) -> Result<(), InitError> {
    // 視窗透過指標存取 panel，因此它必須活得比訊息迴圈久。
    let panel = Panel {
        desktop: Desktop::find().ok_or(InitError)?,
        monitor: SystemMonitor::new(),
        background: Background::default(),
        resource_label: Cell::new(ptr::null_mut()),
        ticks: Cell::new(0),
    };

    unsafe {
        let hwnd = create_window(&panel).ok_or(InitError)?;
        hotkeys::register(hwnd);
        tray::add(hwnd, WM_TRAYICON);
        SetTimer(hwnd, TIMER_ID, TIMER_INTERVAL_MS, None);

        panel.desktop.toggle();
        if show_gui {
            show_and_focus(hwnd);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

unsafe fn create_window(panel: &Panel) -> Option<HWND> {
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
        w!("GhostDesk Control Panel"),
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        640,
        360,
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
            WM_CREATE => self.create_controls(hwnd),
            WM_PAINT => {
                self.paint(hwnd);
                return Some(0);
            }
            WM_COMMAND => self.on_command(hwnd, wparam & 0xFFFF),
            WM_HOTKEY => match wparam as i32 {
                hotkeys::TOGGLE => self.desktop.toggle(),
                hotkeys::EXIT => quit(hwnd),
                hotkeys::SHOW_UI => show_and_focus(hwnd),
                _ => {}
            },
            WM_TIMER if wparam == TIMER_ID => self.on_tick(),
            WM_SHOW_EXISTING => show_and_focus(hwnd),
            WM_TRAYICON => match lparam as u32 {
                WM_LBUTTONDBLCLK if IsWindowVisible(hwnd) != 0 => {
                    ShowWindow(hwnd, SW_HIDE);
                }
                WM_LBUTTONDBLCLK => show_and_focus(hwnd),
                WM_RBUTTONUP => self.show_tray_menu(hwnd),
                _ => {}
            },
            // 低 4 位元由系統保留，比對前必須遮掉。
            WM_SYSCOMMAND if wparam & 0xFFF0 == SC_MINIMIZE as usize => {
                ShowWindow(hwnd, SW_HIDE);
                return Some(0);
            }
            WM_DESTROY => {
                self.desktop.restore();
                tray::remove(hwnd);
                hotkeys::unregister(hwnd);
                PostQuitMessage(0);
            }
            _ => {}
        }
        None
    }

    unsafe fn create_controls(&self, hwnd: HWND) {
        let push = BS_PUSHBUTTON as u32;
        let check = BS_AUTOCHECKBOX as u32;
        let button = w!("BUTTON");
        add_child(
            hwnd,
            button,
            w!("Toggle Desktop"),
            push,
            [10, 10, 120, 30],
            ID_TOGGLE,
        );
        add_child(
            hwnd,
            button,
            w!("Auto Start"),
            check,
            [10, 50, 120, 20],
            ID_AUTOSTART,
        );
        add_child(
            hwnd,
            button,
            w!("Custom Background"),
            push,
            [10, 80, 140, 25],
            ID_BACKGROUND_BROWSE,
        );
        add_child(hwnd, button, w!("Exit"), push, [10, 115, 60, 25], ID_EXIT);
        // 靜態標籤預設即靠左（SS_LEFT = 0）。
        self.resource_label.set(add_child(
            hwnd,
            w!("STATIC"),
            w!("System Resources: Loading..."),
            0,
            [10, 150, 300, 20],
            0,
        ));
        sync_autostart_checkbox(hwnd);
    }

    unsafe fn paint(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut area = RECT::default();
        GetClientRect(hwnd, &mut area);
        self.background.paint(hdc, &area);
        EndPaint(hwnd, &ps);
    }

    unsafe fn on_command(&self, hwnd: HWND, id: usize) {
        match id {
            ID_TOGGLE => self.desktop.toggle(),
            ID_AUTOSTART => {
                let enable = IsDlgButtonChecked(hwnd, ID_AUTOSTART as i32) == BST_CHECKED;
                if !autostart::set_enabled(enable) {
                    sync_autostart_checkbox(hwnd); // 寫入失敗，讓核取方塊反映實際狀態
                }
            }
            ID_BACKGROUND_BROWSE => {
                if let Some(path) = choose_background(hwnd) {
                    self.background.set_custom(path);
                    InvalidateRect(hwnd, ptr::null(), 1);
                }
            }
            ID_SHOW_UI => show_and_focus(hwnd),
            ID_EXIT => quit(hwnd),
            _ => {}
        }
    }

    unsafe fn on_tick(&self) {
        self.desktop.track_cursor();

        let ticks = self.ticks.get().wrapping_add(1);
        self.ticks.set(ticks);
        if ticks % TICKS_PER_RESOURCE_UPDATE == 0 {
            let text = wide(self.monitor.summary());
            SetWindowTextW(self.resource_label.get(), text.as_ptr());
        }
    }

    unsafe fn show_tray_menu(&self, hwnd: HWND) {
        let toggle_label = if self.desktop.is_hidden() {
            w!("Show(Ctrl+Shift+D)")
        } else {
            w!("Hide(Ctrl+Shift+D)")
        };
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, ID_TOGGLE, toggle_label);
        AppendMenuW(menu, MF_STRING, ID_SHOW_UI, w!("Show UI(Ctrl+Shift+U)"));
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, ID_EXIT, w!("Exit(Ctrl+Shift+Q)"));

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

unsafe fn add_child(
    parent: HWND,
    class: PCWSTR,
    text: PCWSTR,
    style: u32,
    [x, y, width, height]: [i32; 4],
    id: usize,
) -> HWND {
    CreateWindowExW(
        0,
        class,
        text,
        WS_VISIBLE | WS_CHILD | style,
        x,
        y,
        width,
        height,
        parent,
        id as HMENU,
        ptr::null_mut(),
        ptr::null(),
    )
}

unsafe fn sync_autostart_checkbox(hwnd: HWND) {
    let state = if autostart::is_enabled() {
        BST_CHECKED
    } else {
        BST_UNCHECKED
    };
    CheckDlgButton(hwnd, ID_AUTOSTART as i32, state);
}

unsafe fn show_and_focus(hwnd: HWND) {
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

/// 清理工作集中在 `WM_DESTROY`，所有結束途徑都走同一條路。
unsafe fn quit(hwnd: HWND) {
    DestroyWindow(hwnd);
}

/// 讓使用者挑選背景圖，回傳以 NUL 結尾的路徑；取消時回傳 `None`。
unsafe fn choose_background(owner: HWND) -> Option<Vec<u16>> {
    let mut path = vec![0u16; 1024];
    let mut dialog = OPENFILENAMEW {
        lStructSize: mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrFilter: w!("Bitmap Files\0*.bmp\0JPEG Files\0*.jpg;*.jpeg\0All Files\0*.*\0"),
        nFilterIndex: 1,
        Flags: OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut dialog) == 0 {
        return None;
    }
    let length = path.iter().position(|&unit| unit == 0)?;
    path.truncate(length + 1);
    Some(path)
}
