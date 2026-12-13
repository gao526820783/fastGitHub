// 把图标资源编进 exe，桌面快捷方式和资源管理器才会显示闪电图标
// （eframe 的 with_icon 只设置运行时的窗口图标，不写入 PE 资源）
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    {
        let mut resource = winres::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        if let Err(err) = resource.compile() {
            // 缺少 rc.exe 时只影响桌面图标，不应让整个构建失败
            println!("cargo:warning=图标资源编译失败，桌面图标将使用系统默认图标：{err}");
        }
    }
}
