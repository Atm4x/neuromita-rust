#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod album;
mod camera;
mod controller;
mod present;
mod presets;
mod reading;
mod render;
mod roster;
mod worker;
mod view {
    include!(concat!(env!("OUT_DIR"), "/panel.rs"));
}

use neuromita::panel::preview;
use std::{env, fs, process::ExitCode};
fn run() -> Result<(), String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let root = exe.parent().ok_or("面板路径无效。")?;
    let mut args = env::args_os().skip(1);
    let mut fresh = false;
    if let Some(arg) = args.next() {
        if arg == "--verify-connection" {
            return worker::check(root);
        }
        if arg == "--preview-pages" {
            return render::pages(
                &std::path::PathBuf::from(args.next().ok_or("缺少导出目录。")?),
                args.next().map(std::path::PathBuf::from).as_deref(),
            )
            .map_err(|e| e.to_string());
        }
        if arg != "--fresh" || args.next().is_some() {
            return Err("未知的面板参数。".into());
        }
        fresh = true;
    }
    let runtime = root.join("Runtime");
    fs::create_dir_all(&runtime).map_err(|_| "请先完整解压到本机可写目录。")?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(runtime.join("panel-window.lock"))
        .map_err(|_| "无法创建面板运行文件。")?;
    lock.try_lock().map_err(|_| {
        if fresh {
            "米塔面板已打开。请在已有窗口的首页选择「新建空白测试档」。"
        } else {
            "米塔面板已打开，请从任务栏切换到已有窗口。"
        }
    })?;
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()
        .map_err(|e| e.to_string())?;
    let ui = view::Studio::new().map_err(|e| e.to_string())?;
    controller::run(ui, fresh).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(text) => {
            eprintln!("{text}");
            if env::args_os().len() == 1 || env::args_os().nth(1).is_some_and(|a| a == "--fresh") {
                let body: Vec<u16> = text.encode_utf16().chain([0]).collect();
                let title: Vec<u16> = "NeuroMita · 米塔控制台".encode_utf16().chain([0]).collect();
                // SAFETY: both NUL-terminated strings live through MessageBoxW.
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                        std::ptr::null_mut(),
                        body.as_ptr(),
                        title.as_ptr(),
                        0x40,
                    );
                }
            }
            ExitCode::FAILURE
        }
    }
}
