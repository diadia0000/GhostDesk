//! 命令列參數。

use std::ffi::OsStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// 開啟控制面板。
    ShowGui,
    /// 隱藏／顯示桌面。
    Toggle,
    Hide,
    /// 顯示桌面；GhostDesk 沒在執行時也能用來救回被隱藏的工作列。
    Show,
    /// 結束執行中的 GhostDesk。
    Exit,
}

impl Command {
    /// 傳給執行中實例時使用的代碼。
    pub fn code(self) -> usize {
        self as usize
    }

    pub fn from_code(code: usize) -> Option<Self> {
        [
            Self::ShowGui,
            Self::Toggle,
            Self::Hide,
            Self::Show,
            Self::Exit,
        ]
        .into_iter()
        .find(|command| command.code() == code)
    }
}

/// 取第一個認得的參數，其餘忽略。
pub fn parse(args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Option<Command> {
    args.into_iter()
        .find_map(|arg| match arg.as_ref().to_str()? {
            "--show-gui" | "-g" => Some(Command::ShowGui),
            "--toggle" => Some(Command::Toggle),
            "--hide" => Some(Command::Hide),
            "--show" => Some(Command::Show),
            "--exit" => Some(Command::Exit),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_arguments_only() {
        assert_eq!(parse(Vec::<&str>::new()), None);
        assert_eq!(parse(["--other", "show-gui"]), None);
        assert_eq!(parse(["--show-gui"]), Some(Command::ShowGui));
        assert_eq!(parse(["--other", "-g"]), Some(Command::ShowGui));
        assert_eq!(parse(["--show"]), Some(Command::Show));
    }

    #[test]
    fn codes_round_trip() {
        for command in [
            Command::ShowGui,
            Command::Toggle,
            Command::Hide,
            Command::Show,
            Command::Exit,
        ] {
            assert_eq!(Command::from_code(command.code()), Some(command));
        }
        assert_eq!(Command::from_code(99), None);
    }
}
