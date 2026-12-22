// 執行檔沿用原本的名稱 GhostDesk.exe。
#![allow(non_snake_case)]
// Release 版不開主控台視窗；Debug 版保留以便觀察輸出。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("GhostDesk 只支援 Windows，請加上 --target x86_64-pc-windows-gnu（或 -msvc）");

mod autostart;
mod background;
mod desktop;
mod hotkeys;
mod instance;
mod monitor;
mod panel;
mod tray;
mod util;

use std::ffi::OsStr;
use std::process::ExitCode;

use windows_sys::core::w;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

fn main() -> ExitCode {
    let show_gui = wants_gui(std::env::args_os().skip(1));

    // 互斥鎖必須活到程式結束。
    let _instance = match instance::acquire(show_gui) {
        Some(guard) => guard,
        None => return ExitCode::SUCCESS,
    };

    match panel::run(show_gui) {
        Ok(()) => ExitCode::SUCCESS,
        Err(panel::InitError) => {
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    w!("Init failed"),
                    w!("Error"),
                    MB_OK | MB_ICONERROR,
                );
            }
            ExitCode::FAILURE
        }
    }
}

fn wants_gui(args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> bool {
    args.into_iter()
        .any(|arg| arg.as_ref() == "--show-gui" || arg.as_ref() == "-g")
}

#[cfg(test)]
mod tests {
    use super::wants_gui;

    #[test]
    fn gui_is_opt_in() {
        assert!(!wants_gui(Vec::<&str>::new()));
        assert!(!wants_gui(["--other", "show-gui"]));
        assert!(wants_gui(["--show-gui"]));
        assert!(wants_gui(["--other", "-g"]));
    }
}
