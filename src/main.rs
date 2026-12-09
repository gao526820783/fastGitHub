//! GitHub 加速助手 - 主入口（原生 GUI，无控制台/无浏览器/无 HTTP 服务）
// Windows 下使用 windows 子系统，不弹出命令行窗口
#![cfg_attr(windows, windows_subsystem = "windows")]

mod api;
mod git;
mod gitproxy;
mod hosts;
mod network;
mod proxy;
mod ssh;
mod utils;
mod wrappers;
mod ui;

use std::process::Command;

const PROXY_PORT: u16 = 17891;
const WINDOW_W: f32 = 1040.0;
const WINDOW_H: f32 = 700.0;

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Windows 下自动请求管理员权限（hosts 加速需要），--no-elevate 可跳过
    #[cfg(windows)]
    if !args.iter().any(|a| a == "--elevated" || a == "--no-elevate") && !utils::is_admin() {
        // 默认不提权：智能代理等核心功能无需管理员权限。
        // 仅当用户显式传 --elevate 时才请求提权，避免每次启动都弹 UAC。
        if args.iter().any(|a| a == "--elevate") && elevate(&args) {
            return;
        }
    }

    // 启动 Git 专用智能代理（后台线程，随窗口生命周期运行）
    match gitproxy::start(PROXY_PORT) {
        Ok(_) => {}
        Err(_) => {}
    }

    // 启动原生窗口界面
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([WINDOW_W, WINDOW_H])
            .with_min_inner_size([760.0, 520.0])
            .with_title("GitHub 加速助手")
            .with_resizable(true),
        ..Default::default()
    };

    let _ = eframe::run_native(
        "GitHub 加速助手",
        options,
        Box::new(|cc| Ok(Box::new(ui::App::new(cc)))),
    );
}

/// 通过 PowerShell 以管理员身份重新启动自身
#[cfg(windows)]
fn elevate(args: &[String]) -> bool {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe_path = exe.to_string_lossy().to_string();
    let mut pass_through: Vec<String> = vec!["--elevated".to_string()];
    pass_through.extend_from_slice(&args[1..]);
    let arg_str = pass_through
        .iter()
        .map(|a| format!("'{}'", a.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",");
    let ps = format!(
        "Start-Process -FilePath '{}' -ArgumentList @({}) -Verb RunAs -WindowStyle Normal",
        exe_path.replace('\'', "''"),
        arg_str
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-Command", &ps]);
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
    match cmd.status() {
        Ok(s) => s.success(),
        Err(_) => false,
    }
}
