//! GitHub 加速助手 - 主入口
mod api;
mod git;
mod gitproxy;
mod hosts;
mod network;
mod proxy;
mod server;
mod ssh;
mod utils;
mod wrappers;

use std::process::Command;

const DEFAULT_PORT: u16 = 17890;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let port = args
        .iter()
        .position(|a| a == "--port")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);

    // Windows 下自动请求管理员权限（hosts 加速需要），--no-elevate 可跳过
    #[cfg(windows)]
    if !args.iter().any(|a| a == "--elevated" || a == "--no-elevate") && !utils::is_admin() {
        if elevate(&args) {
            return; // 已拉起 elevated 实例，当前实例退出
        }
        eprintln!("[提示] 未获取管理员权限，hosts 加速功能将不可用（其他功能正常）");
    }

    // 启动 Git 专用智能代理
    let proxy_port: u16 = 17891;
    match gitproxy::start(proxy_port) {
        Ok(_) => println!("[Git 智能代理] 已启动: http://127.0.0.1:{}", proxy_port),
        Err(e) => eprintln!("[Git 智能代理] 启动失败: {}", e),
    }

    let url = format!("http://127.0.0.1:{}", port);
    println!("╔══════════════════════════════════════════╗");
    println!("║       GitHub 加速助手 v{}              ║", env!("CARGO_PKG_VERSION"));
    println!("╠══════════════════════════════════════════╣");
    println!("║  控制面板: {}", url);
    println!("║  关闭窗口即可停止服务                   ║");
    println!("╚══════════════════════════════════════════╝");
    println!();

    // 延迟打开浏览器
    let url_clone = url.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(600));
        open_browser(&url_clone);
    });

    if let Err(e) = server::start(port) {
        eprintln!("[启动失败] {}", e);
        eprintln!("按回车键退出...");
        let mut input = String::new();
        use std::io::Read;
        let _ = std::io::stdin().read_to_string(&mut input);
    }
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

fn open_browser(url: &str) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/c", "start", "", url]);
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
        let _ = cmd.spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}
