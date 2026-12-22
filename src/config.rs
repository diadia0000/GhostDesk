//! 使用者設定，存成 `%APPDATA%\GhostDesk\config.ini`（UTF-8，每行 `key = value`）。

use std::fs;
use std::io;
use std::path::PathBuf;

use crate::hotkeys::{Action, Hotkey};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub hide_icons: bool,
    pub hide_taskbar: bool,
    /// 桌面隱藏時，游標靠近螢幕邊緣會暫時叫出工作列。
    pub reveal_on_hover: bool,
    pub hide_on_start: bool,
    /// 控制面板背景圖；`None` 使用內建圖片。
    pub background: Option<String>,
    /// 依 `Action` 的順序排列；`None` 表示不使用快捷鍵。
    pub hotkeys: [Option<Hotkey>; Action::ALL.len()],
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hide_icons: true,
            hide_taskbar: true,
            reveal_on_hover: true,
            hide_on_start: true,
            background: None,
            hotkeys: Action::ALL.map(|action| Some(action.default_hotkey())),
        }
    }
}

impl Config {
    /// 檔案不存在或無法讀取時使用預設值。
    pub fn load() -> Self {
        path()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        let path = path().ok_or(io::ErrorKind::NotFound)?;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // 先寫暫存檔再更名，中途斷電也不會留下半份設定。
        let temporary = path.with_extension("ini.tmp");
        fs::write(&temporary, self.serialize())?;
        fs::rename(temporary, path)
    }

    /// 看不懂的行與無效的值會被忽略，該項維持預設值。
    fn parse(text: &str) -> Self {
        let mut config = Self::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "hide_icons" => read_bool(value, &mut config.hide_icons),
                "hide_taskbar" => read_bool(value, &mut config.hide_taskbar),
                "reveal_on_hover" => read_bool(value, &mut config.reveal_on_hover),
                "hide_on_start" => read_bool(value, &mut config.hide_on_start),
                "background" => config.background = (!value.is_empty()).then(|| value.to_owned()),
                _ => {
                    let action = Action::ALL.into_iter().find(|action| action.key() == key);
                    if let Some(action) = action {
                        if value.is_empty() {
                            config.hotkeys[action as usize] = None;
                        } else if let Some(hotkey) = Hotkey::parse(value) {
                            config.hotkeys[action as usize] = Some(hotkey);
                        }
                    }
                }
            }
        }
        config
    }

    fn serialize(&self) -> String {
        let mut text = format!(
            "hide_icons = {}\nhide_taskbar = {}\nreveal_on_hover = {}\nhide_on_start = {}\nbackground = {}\n",
            self.hide_icons,
            self.hide_taskbar,
            self.reveal_on_hover,
            self.hide_on_start,
            self.background.as_deref().unwrap_or_default(),
        );
        for action in Action::ALL {
            let hotkey = self.hotkeys[action as usize].map(|hotkey| hotkey.to_string());
            text += &format!("{} = {}\n", action.key(), hotkey.unwrap_or_default());
        }
        text
    }
}

fn read_bool(value: &str, target: &mut bool) {
    if let Ok(value) = value.parse() {
        *target = value;
    }
}

fn path() -> Option<PathBuf> {
    let folder = std::env::var_os("APPDATA").filter(|folder| !folder.is_empty())?;
    Some(PathBuf::from(folder).join("GhostDesk").join("config.ini"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut config = Config {
            hide_icons: false,
            reveal_on_hover: false,
            background: Some(r"C:\我的 圖片\a=b.png".into()),
            ..Config::default()
        };
        config.hotkeys[Action::Toggle as usize] = Hotkey::parse("Ctrl+Alt+F9");
        config.hotkeys[Action::Exit as usize] = None;
        assert_eq!(Config::parse(&config.serialize()), config);
        assert_eq!(
            Config::parse(&Config::default().serialize()),
            Config::default()
        );
    }

    #[test]
    fn bad_input_falls_back_to_defaults() {
        let text = "\u{feff}hide_icons = maybe\r\nnonsense\r\nunknown = 1\r\nhotkey_exit = Q\r\nhide_taskbar = false\r\n";
        let expected = Config {
            hide_taskbar: false,
            ..Config::default()
        };
        assert_eq!(Config::parse(text), expected);
    }
}
