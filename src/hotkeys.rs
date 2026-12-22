//! 全域快捷鍵的表示、解析與註冊。

use std::fmt;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Toggle,
    OpenPanel,
    Exit,
}

impl Action {
    pub const ALL: [Self; 3] = [Self::Toggle, Self::OpenPanel, Self::Exit];

    /// 設定檔中的名稱。
    pub fn key(self) -> &'static str {
        match self {
            Self::Toggle => "hotkey_toggle",
            Self::OpenPanel => "hotkey_open_panel",
            Self::Exit => "hotkey_exit",
        }
    }

    pub fn default_hotkey(self) -> Hotkey {
        let key = match self {
            Self::Toggle => b'D',
            Self::OpenPanel => b'U',
            Self::Exit => b'Q',
        };
        Hotkey {
            modifiers: MOD_CONTROL | MOD_SHIFT,
            key,
        }
    }

    /// `WM_HOTKEY` 的識別碼。
    fn id(self) -> i32 {
        self as i32 + 1
    }

    pub fn from_id(id: usize) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.id() as usize == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    modifiers: HOT_KEY_MODIFIERS,
    /// 虛擬鍵碼。
    key: u8,
}

const MODIFIERS: [(HOT_KEY_MODIFIERS, &str); 4] = [
    (MOD_CONTROL, "Ctrl"),
    (MOD_ALT, "Alt"),
    (MOD_SHIFT, "Shift"),
    (MOD_WIN, "Win"),
];

/// 字母、數字與 F1–F24 之外可用的按鍵。
const NAMED_KEYS: [(u8, &str); 11] = [
    (0x13, "Pause"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x2D, "Insert"),
];
const VK_F1: u8 = 0x70;
const VK_F24: u8 = 0x87;

impl Hotkey {
    /// 必須含 Ctrl、Alt 或 Win，否則會搶走其他程式的一般輸入。
    pub fn new(modifiers: HOT_KEY_MODIFIERS, key: u8) -> Option<Self> {
        let has_modifier = modifiers & (MOD_CONTROL | MOD_ALT | MOD_WIN) != 0;
        (has_modifier && key_name(key).is_some()).then_some(Self { modifiers, key })
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut modifiers = 0;
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            let modifier = MODIFIERS
                .iter()
                .find(|(_, name)| name.eq_ignore_ascii_case(part));
            match modifier {
                Some((flag, _)) => modifiers |= flag,
                None if key.is_none() => key = Some(parse_key(part)?),
                None => return None,
            }
        }
        Self::new(modifiers, key?)
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (flag, name) in MODIFIERS {
            if self.modifiers & flag != 0 {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&key_name(self.key).unwrap_or_default())
    }
}

fn key_name(key: u8) -> Option<String> {
    match key {
        b'A'..=b'Z' | b'0'..=b'9' => Some(char::from(key).to_string()),
        VK_F1..=VK_F24 => Some(format!("F{}", key - VK_F1 + 1)),
        _ => NAMED_KEYS
            .iter()
            .find(|(code, _)| *code == key)
            .map(|(_, name)| (*name).to_owned()),
    }
}

fn parse_key(name: &str) -> Option<u8> {
    (0..=u8::MAX).find(|&key| key_name(key).is_some_and(|known| known.eq_ignore_ascii_case(name)))
}

/// 註冊快捷鍵；組合鍵已被其他程式占用時回傳 `false`。
pub fn register(hwnd: HWND, action: Action, hotkey: Hotkey) -> bool {
    unsafe {
        RegisterHotKey(
            hwnd,
            action.id(),
            hotkey.modifiers | MOD_NOREPEAT,
            hotkey.key.into(),
        ) != 0
    }
}

pub fn unregister_all(hwnd: HWND) {
    for action in Action::ALL {
        unsafe { UnregisterHotKey(hwnd, action.id()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trips() {
        for text in [
            "Ctrl+Shift+D",
            "Ctrl+Alt+Shift+Win+F24",
            "Alt+PageUp",
            "Win+0",
        ] {
            assert_eq!(Hotkey::parse(text).unwrap().to_string(), text);
        }
        assert_eq!(
            Hotkey::parse(" shift + CTRL+ d "),
            Some(Action::Toggle.default_hotkey())
        );
    }

    #[test]
    fn rejects_unusable_combinations() {
        for text in [
            "",
            "D",
            "Shift+D",
            "Ctrl",
            "Ctrl+",
            "Ctrl+A+B",
            "Ctrl+Nope",
            "F5",
        ] {
            assert_eq!(Hotkey::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn ids_map_back_to_actions() {
        for action in Action::ALL {
            assert_eq!(Action::from_id(action.id() as usize), Some(action));
        }
        assert_eq!(Action::from_id(0), None);
    }
}
