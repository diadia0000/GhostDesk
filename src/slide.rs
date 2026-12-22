//! 工作列滑入、滑出的動畫。
//!
//! 移動的是工作列的螢幕截圖，真正的工作列只切換顯示狀態，不會被搬動。

use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, ShowWindow,
    SystemParametersInfoW, UpdateLayeredWindow, SPI_GETCLIENTAREAANIMATION, SW_SHOWNOACTIVATE,
    ULW_OPAQUE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::gfx::Surface;
use crate::util::module_handle;

const CLASS: PCWSTR = w!("GhostDesk_FakeTaskbar");
const DURATION: Duration = Duration::from_millis(160);
const FRAME: Duration = Duration::from_millis(8);

/// 工作列停靠在螢幕的哪一邊。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn of(taskbar: &RECT, monitor: &RECT) -> Self {
        let before_middle = |low, high, monitor_low, monitor_high| {
            i64::from(low) + i64::from(high) < i64::from(monitor_low) + i64::from(monitor_high)
        };
        if taskbar.right - taskbar.left >= taskbar.bottom - taskbar.top {
            if before_middle(taskbar.top, taskbar.bottom, monitor.top, monitor.bottom) {
                Self::Top
            } else {
                Self::Bottom
            }
        } else if before_middle(taskbar.left, taskbar.right, monitor.left, monitor.right) {
            Self::Left
        } else {
            Self::Right
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    In,
    Out,
}

/// 蓋在工作列位置上的截圖視窗，離開作用域時銷毀。
pub struct Slider<'a> {
    hwnd: HWND,
    image: &'a Surface,
    rest: RECT,
    edge: Edge,
}

impl<'a> Slider<'a> {
    /// 截圖大小與工作列不符（例如解析度剛改變）時回傳 `None`。
    pub fn new(image: &'a Surface, rest: RECT, edge: Edge, direction: Direction) -> Option<Self> {
        if (image.width, image.height) != (rest.right - rest.left, rest.bottom - rest.top) {
            return None;
        }
        let style =
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
        let hwnd = unsafe {
            CreateWindowExW(
                style,
                CLASS,
                ptr::null(),
                WS_POPUP,
                rest.left,
                rest.top,
                image.width,
                image.height,
                ptr::null_mut(),
                ptr::null_mut(),
                module_handle(),
                ptr::null(),
            )
        };
        if hwnd.is_null() {
            return None;
        }
        let slider = Self {
            hwnd,
            image,
            rest,
            edge,
        };
        slider.place(if direction == Direction::In { 0.0 } else { 1.0 });
        unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        Some(slider)
    }

    /// `shown` 為 0（只露出 1 像素）到 1（完整顯示）。
    fn place(&self, shown: f32) {
        let (visible, source) = visible_part(&self.rest, self.edge, shown);
        let position = POINT {
            x: visible.left,
            y: visible.top,
        };
        let size = SIZE {
            cx: visible.right - visible.left,
            cy: visible.bottom - visible.top,
        };
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                ptr::null_mut(),
                &position,
                &size,
                self.image.dc(),
                &source,
                0,
                ptr::null(),
                ULW_OPAQUE,
            );
        }
    }
}

impl Drop for Slider<'_> {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
    }
}

/// 同時播放所有工作列的動畫，結束後才返回。
pub fn play(sliders: &[Slider], direction: Direction) {
    if sliders.is_empty() {
        return;
    }
    let start = Instant::now();
    loop {
        let time = (start.elapsed().as_secs_f32() / DURATION.as_secs_f32()).min(1.0);
        let eased = 1.0 - (1.0 - time).powi(3);
        let shown = match direction {
            Direction::In => eased,
            Direction::Out => 1.0 - eased,
        };
        for slider in sliders {
            slider.place(shown);
        }
        if time >= 1.0 {
            return;
        }
        thread::sleep(FRAME);
    }
}

/// 使用者是否在 Windows 設定中保留動畫效果。
pub fn animations_enabled() -> bool {
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            ptr::from_mut(&mut enabled).cast(),
            0,
        );
    }
    enabled != 0
}

pub fn register_class() {
    let class = WNDCLASSW {
        lpfnWndProc: Some(DefWindowProcW),
        hInstance: module_handle(),
        lpszClassName: CLASS,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
}

/// 工作列往停靠邊移出後仍在原範圍內的部分，以及它在截圖中的起點。
///
/// 只畫原範圍內的部分，截圖才不會跑到相鄰的螢幕上。
fn visible_part(rest: &RECT, edge: Edge, shown: f32) -> (RECT, POINT) {
    let extent = match edge {
        Edge::Top | Edge::Bottom => rest.bottom - rest.top,
        Edge::Left | Edge::Right => rest.right - rest.left,
    };
    let shown = ((extent as f32 * shown).round() as i32).clamp(1, extent.max(1));
    let hidden = extent - shown;
    let mut part = *rest;
    let mut source = POINT { x: 0, y: 0 };
    match edge {
        Edge::Bottom => part.top += hidden,
        Edge::Right => part.left += hidden,
        Edge::Top => {
            part.bottom -= hidden;
            source.y = hidden;
        }
        Edge::Left => {
            part.right -= hidden;
            source.x = hidden;
        }
    }
    (part, source)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: RECT = rect(1920, 0, 3840, 1080);

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn tuple(rect: RECT) -> (i32, i32, i32, i32) {
        (rect.left, rect.top, rect.right, rect.bottom)
    }

    #[test]
    fn detects_docked_edge() {
        assert_eq!(
            Edge::of(&rect(1920, 1040, 3840, 1080), &MONITOR),
            Edge::Bottom
        );
        assert_eq!(Edge::of(&rect(1920, 0, 3840, 40), &MONITOR), Edge::Top);
        assert_eq!(Edge::of(&rect(1920, 0, 1980, 1080), &MONITOR), Edge::Left);
        assert_eq!(Edge::of(&rect(3780, 0, 3840, 1080), &MONITOR), Edge::Right);
    }

    #[test]
    fn slides_towards_the_docked_edge() {
        let bottom = rect(0, 1040, 1920, 1080);
        let (part, source) = visible_part(&bottom, Edge::Bottom, 0.25);
        assert_eq!((tuple(part), source.y), ((0, 1070, 1920, 1080), 0));

        let top = rect(0, 0, 1920, 40);
        let (part, source) = visible_part(&top, Edge::Top, 0.25);
        assert_eq!((tuple(part), source.y), ((0, 0, 1920, 10), 30));

        let left = rect(0, 0, 60, 1080);
        let (part, source) = visible_part(&left, Edge::Left, 0.5);
        assert_eq!((tuple(part), source.x), ((0, 0, 30, 1080), 30));
    }

    #[test]
    fn never_empty_and_fully_shown_at_rest() {
        let bottom = rect(0, 1040, 1920, 1080);
        assert_eq!(
            tuple(visible_part(&bottom, Edge::Bottom, 0.0).0),
            (0, 1079, 1920, 1080)
        );
        assert_eq!(
            tuple(visible_part(&bottom, Edge::Bottom, 1.0).0),
            tuple(bottom)
        );
    }
}
