@echo off
chcp 65001 >nul
cd /d "%~dp0"

echo ============================================
echo   浏览器加速已整合进主程序
echo ============================================
echo.
echo 旧的 nginx 无 SNI 反代（17894 端口 + URL 改写）已经废弃：
echo 改写页面里的绝对 URL 会破坏前端内嵌数据，页面会一直停在骨架屏。
echo.
echo 现在请直接运行主程序，在界面里按需启用：
echo   「浏览器加速」  - 系统 PAC 分流，浏览器访问 GitHub 走本地代理
echo   「浏览器 MITM」 - 本地终止 TLS、上游不带 SNI，不改写任何 URL
echo.

if not exist "github-accelerator.exe" (
    echo [错误] 找不到 github-accelerator.exe
    echo 请先运行 cargo build --release 并把产物复制到本目录
    pause
    exit /b 1
)

start "" "github-accelerator.exe"
