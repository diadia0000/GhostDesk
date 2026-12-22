// 執行檔沿用原本的名稱 GhostDesk.exe。
#![allow(non_snake_case)]
// Release 版不開主控台視窗；Debug 版保留以便觀察輸出。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("GhostDesk 只支援 Windows，請加上 --target x86_64-pc-windows-gnu（或 -msvc）");

mod autostart;
mod cli;
mod config;
mod desktop;
mod gfx;
mod hotkeys;
mod instance;
mod monitor;
mod panel;
mod slide;
mod tray;
mod util;
mod view;

use std::process::ExitCode;

use windows_sys::core::w;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

use cli::Command;

fn main() -> ExitCode {
    let command = cli::parse(std::env::args_os().skip(1));

    // 互斥鎖必須活到程式結束。
    let _instance = match instance::acquire(command) {
        Some(guard) => guard,
        None => return ExitCode::SUCCESS,
    };

    // 沒有其他實例在執行，這兩個命令不需要啟動完整程式。
    match command {
        Some(Command::Show) => {
            desktop::rescue();
            return ExitCode::SUCCESS;
        }
        Some(Command::Exit) => return ExitCode::SUCCESS,
        _ => {}
    }

    match panel::run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(panel::InitError) => {
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    w!("GhostDesk couldn't create its window. Restart Windows and try again."),
                    w!("GhostDesk"),
                    MB_OK | MB_ICONERROR,
                );
            }
            ExitCode::FAILURE
        }
    }
}
