//! 控制面板的版面與繪製。所有尺寸都是 96 DPI 下的邏輯像素。

use crate::gfx::{Align, Area, Canvas, Image, TextStyle};

pub const CLIENT_WIDTH: f32 = 900.0;
pub const CLIENT_HEIGHT: f32 = 520.0;

pub const ID_TOGGLE: usize = 1001;
pub const ID_EXIT: usize = 1002;
pub const ID_AUTOSTART: usize = 1003;
pub const ID_BACKGROUND_BROWSE: usize = 1006;
pub const ID_BACKGROUND_RESET: usize = 1007;
pub const ID_HIDE_ICONS: usize = 1010;
pub const ID_HIDE_TASKBAR: usize = 1011;
pub const ID_REVEAL: usize = 1012;
pub const ID_HIDE_ON_START: usize = 1013;
/// 依 `Action` 的順序連續編號。
pub const ID_HOTKEY_FIRST: usize = 1020;
pub const ID_HOTKEY_LAST: usize = 1022;
/// 依 `FOCUS_MINUTES` 的順序連續編號。
pub const ID_FOCUS_FIRST: usize = 1030;
pub const ID_FOCUS_LAST: usize = 1032;
pub const ID_FOCUS_STOP: usize = 1035;

pub const FOCUS_MINUTES: [u64; 3] = [15, 25, 50];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    /// 整列可點的開關。
    Switch,
    /// 整列可點；視窗文字以 Tab 分隔說明與目前按鍵。
    Shortcut,
}

pub struct Control {
    pub id: usize,
    pub kind: Kind,
    pub label: &'static str,
    pub area: Area,
}

const fn control(id: usize, kind: Kind, label: &'static str, area: Area) -> Control {
    Control {
        id,
        kind,
        label,
        area,
    }
}

const PANEL: Area = Area::new(16.0, 16.0, 400.0, 488.0);
const LEFT: f32 = 36.0;
const WIDTH: f32 = 360.0;
const ROW: f32 = 32.0;
const SWITCHES_TOP: f32 = 186.0;
const SHORTCUTS_TOP: f32 = SWITCHES_TOP + ROW * 5.0 + 9.0;
const DIVIDERS: [f32; 3] = [181.0, SHORTCUTS_TOP - 5.0, SHORTCUTS_TOP + ROW * 3.0 + 4.0];
const FOOTER_TOP: f32 = SHORTCUTS_TOP + ROW * 3.0 + 13.0;

const fn row(top: f32, index: usize) -> Area {
    Area::new(LEFT, top + ROW * index as f32, WIDTH, ROW)
}

const fn focus_button(index: usize) -> Area {
    Area::new(192.0 + 70.0 * index as f32, 140.0, 64.0, 30.0)
}

/// 陣列順序就是 Tab 鍵的移動順序。
pub const CONTROLS: [Control; 16] = [
    control(
        ID_TOGGLE,
        Kind::Primary,
        "Hide desktop",
        Area::new(LEFT, 88.0, WIDTH, 40.0),
    ),
    control(ID_FOCUS_FIRST, Kind::Secondary, "15 min", focus_button(0)),
    control(
        ID_FOCUS_FIRST + 1,
        Kind::Secondary,
        "25 min",
        focus_button(1),
    ),
    control(ID_FOCUS_LAST, Kind::Secondary, "50 min", focus_button(2)),
    control(ID_FOCUS_STOP, Kind::Secondary, "Stop", focus_button(2)),
    control(
        ID_HIDE_ICONS,
        Kind::Switch,
        "Hide desktop icons",
        row(SWITCHES_TOP, 0),
    ),
    control(
        ID_HIDE_TASKBAR,
        Kind::Switch,
        "Hide taskbar",
        row(SWITCHES_TOP, 1),
    ),
    control(
        ID_REVEAL,
        Kind::Switch,
        "Show taskbar at the screen edge",
        row(SWITCHES_TOP, 2),
    ),
    control(
        ID_HIDE_ON_START,
        Kind::Switch,
        "Hide when GhostDesk opens",
        row(SWITCHES_TOP, 3),
    ),
    control(
        ID_AUTOSTART,
        Kind::Switch,
        "Start with Windows",
        row(SWITCHES_TOP, 4),
    ),
    control(
        ID_HOTKEY_FIRST,
        Kind::Shortcut,
        "Show or hide desktop",
        row(SHORTCUTS_TOP, 0),
    ),
    control(
        ID_HOTKEY_FIRST + 1,
        Kind::Shortcut,
        "Open this panel",
        row(SHORTCUTS_TOP, 1),
    ),
    control(
        ID_HOTKEY_LAST,
        Kind::Shortcut,
        "Exit GhostDesk",
        row(SHORTCUTS_TOP, 2),
    ),
    control(
        ID_BACKGROUND_BROWSE,
        Kind::Secondary,
        "Change picture",
        Area::new(LEFT, FOOTER_TOP, 124.0, 30.0),
    ),
    control(
        ID_BACKGROUND_RESET,
        Kind::Secondary,
        "Reset picture",
        Area::new(LEFT + 132.0, FOOTER_TOP, 108.0, 30.0),
    ),
    control(
        ID_EXIT,
        Kind::Secondary,
        "Exit",
        Area::new(LEFT + WIDTH - 64.0, FOOTER_TOP, 64.0, 30.0),
    ),
];

pub fn label(id: usize) -> &'static str {
    CONTROLS
        .iter()
        .find(|control| control.id == id)
        .map_or("", |control| control.label)
}

const INK: u32 = 0xFFF1_F3FA;
const INK_SOFT: u32 = 0xFFB9_BFD8;
const WARNING: u32 = 0xFFFF_B4A6;
const ACCENT: u32 = 0xFF62_CBDD;
const ACCENT_HOT: u32 = 0xFF7D_D8E7;
const ACCENT_PRESSED: u32 = 0xFF4E_B4C6;
const ON_ACCENT: u32 = 0xFF08_222A;
const BASE: u32 = 0xFF14_1530;
const PANEL_FILL: u32 = 0xE012_1329;
const HAIRLINE: u32 = 0x24FF_FFFF;
const FILL: u32 = 0x1CFF_FFFF;
const FILL_HOT: u32 = 0x33FF_FFFF;
const FILL_PRESSED: u32 = 0x12FF_FFFF;
const TRACK_OFF: u32 = 0x40FF_FFFF;

const RADIUS: f32 = 6.0;

const fn style(size: f32, semibold: bool, color: u32, align: Align) -> TextStyle {
    TextStyle {
        size,
        semibold,
        color,
        align,
    }
}

/// 不常變動的底圖：背景圖片與半透明面板。
pub fn draw_backdrop(canvas: &Canvas, picture: Option<&Image>) {
    let client = Area::new(0.0, 0.0, CLIENT_WIDTH, CLIENT_HEIGHT);
    // 往外多畫一點，避免縮放後邊緣漏出底色。
    canvas.fill(client.inset(-2.0), 0.0, BASE);
    if let Some(picture) = picture {
        canvas.image_cover(picture, client.inset(-1.0));
    }
    canvas.fill(PANEL, 12.0, PANEL_FILL);
    canvas.stroke(PANEL, 12.0, 1.0, HAIRLINE);
    for y in DIVIDERS {
        canvas.fill(Area::new(LEFT, y, WIDTH, 1.0), 0.0, HAIRLINE);
    }
}

pub struct Status<'a> {
    pub text: &'a str,
    pub is_warning: bool,
    pub resources: &'a str,
    pub focus: &'a str,
}

/// 會隨狀態改變的文字。
pub fn draw_status(canvas: &Canvas, status: &Status) {
    canvas.text(
        "GhostDesk",
        Area::new(LEFT - 3.0, 26.0, 180.0, 30.0),
        style(21.0, true, INK, Align::Left),
    );
    canvas.text(
        status.resources,
        Area::new(LEFT + 130.0, 28.0, 233.0, 28.0),
        style(12.0, false, INK_SOFT, Align::Right),
    );
    let color = if status.is_warning { WARNING } else { INK_SOFT };
    canvas.text(
        status.text,
        Area::new(LEFT - 2.0, 56.0, WIDTH + 4.0, 22.0),
        style(13.0, false, color, Align::Left),
    );
    canvas.text(
        status.focus,
        Area::new(LEFT - 2.0, 140.0, 156.0, 30.0),
        style(13.0, false, INK, Align::Left),
    );
}

#[derive(Clone, Copy, Default)]
pub struct ControlState {
    pub hot: bool,
    pub pressed: bool,
    pub focused: bool,
    pub checked: bool,
    /// 錄製快捷鍵中。
    pub recording: bool,
}

impl ControlState {
    fn pick(self, normal: u32, hot: u32, pressed: u32) -> u32 {
        if self.pressed {
            pressed
        } else if self.hot {
            hot
        } else {
            normal
        }
    }
}

/// 畫布原點是控制項的左上角。
pub fn draw_control(canvas: &Canvas, kind: Kind, text: &str, size: Area, state: ControlState) {
    let area = Area::new(0.0, 0.0, size.width, size.height);
    match kind {
        Kind::Primary => {
            canvas.fill(area, RADIUS, state.pick(ACCENT, ACCENT_HOT, ACCENT_PRESSED));
            canvas.text(text, area, style(14.0, true, ON_ACCENT, Align::Center));
        }
        Kind::Secondary => {
            canvas.fill(area, RADIUS, state.pick(FILL, FILL_HOT, FILL_PRESSED));
            canvas.stroke(area, RADIUS, 1.0, HAIRLINE);
            canvas.text(text, area, style(13.0, false, INK, Align::Center));
        }
        Kind::Switch => {
            draw_row_label(canvas, text, area, 60.0);
            let track = switch_track(area);
            let (fill, knob, x) = if state.checked {
                (
                    state.pick(ACCENT, ACCENT_HOT, ACCENT_PRESSED),
                    ON_ACCENT,
                    23.0,
                )
            } else {
                (state.pick(FILL, FILL_HOT, FILL_PRESSED), INK_SOFT, 3.0)
            };
            canvas.fill(track, 10.0, fill);
            if !state.checked {
                canvas.stroke(track, 10.0, 1.0, TRACK_OFF);
            }
            canvas.fill(Area::new(track.x + x, track.y + 3.0, 14.0, 14.0), 7.0, knob);
        }
        Kind::Shortcut => {
            let (label, keys) = text.split_once('\t').unwrap_or((text, ""));
            draw_row_label(canvas, label, area, 178.0);
            let chip = shortcut_chip(area);
            canvas.fill(chip, RADIUS, state.pick(FILL, FILL_HOT, FILL_PRESSED));
            let (line, ink) = if state.recording {
                (ACCENT, ACCENT)
            } else {
                (HAIRLINE, INK)
            };
            canvas.stroke(chip, RADIUS, 1.0, line);
            canvas.text(keys, chip, style(12.0, false, ink, Align::Center));
        }
    }
    if state.focused {
        // 整列的控制項只框住右側的操作部分，才不會壓到說明文字。
        let (target, radius, ring) = match kind {
            Kind::Primary => (area, RADIUS, INK),
            Kind::Secondary => (area, RADIUS, ACCENT),
            Kind::Switch => (switch_track(area).inset(-4.0), 14.0, INK),
            Kind::Shortcut => (shortcut_chip(area), RADIUS, ACCENT),
        };
        canvas.stroke(target, radius, 2.0, ring);
    }
}

/// 右側留 4 像素給焦點框。
fn switch_track(row: Area) -> Area {
    Area::new(row.width - 44.0, (row.height - 20.0) / 2.0, 40.0, 20.0)
}

fn shortcut_chip(row: Area) -> Area {
    Area::new(row.width - 170.0, 3.0, 170.0, row.height - 6.0)
}

fn draw_row_label(canvas: &Canvas, text: &str, area: Area, reserved: f32) {
    canvas.text(
        text,
        Area::new(-2.0, 0.0, area.width - reserved, area.height),
        style(13.0, false, INK, Align::Left),
    );
}

/// 剩餘時間，格式為 `mm:ss`，不足一秒的部分進位。
pub fn format_remaining(remaining: std::time::Duration) -> String {
    let seconds = remaining.as_millis().div_ceil(1000);
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn remaining_time_rounds_up() {
        assert_eq!(format_remaining(Duration::from_secs(25 * 60)), "25:00");
        assert_eq!(format_remaining(Duration::from_millis(59_001)), "01:00");
        assert_eq!(format_remaining(Duration::from_millis(1)), "00:01");
        assert_eq!(format_remaining(Duration::ZERO), "00:00");
    }

    #[test]
    fn controls_fit_the_panel_without_overlapping() {
        for (index, a) in CONTROLS.iter().enumerate() {
            let (x, y) = (a.area.x, a.area.y);
            assert!(
                x >= PANEL.x && x + a.area.width <= PANEL.x + PANEL.width,
                "{}",
                a.label
            );
            assert!(
                y >= PANEL.y && y + a.area.height <= PANEL.y + PANEL.height,
                "{}",
                a.label
            );
            for b in &CONTROLS[index + 1..] {
                // 「Stop」與時間按鈕不會同時顯示，刻意共用位置。
                let apart = x + a.area.width <= b.area.x
                    || b.area.x + b.area.width <= x
                    || y + a.area.height <= b.area.y
                    || b.area.y + b.area.height <= y;
                assert!(apart || b.id == ID_FOCUS_STOP, "{} / {}", a.label, b.label);
            }
        }
    }
}
