@echo off
chcp 65001 >nul
cd /d "%~dp0"

if not exist "github-accelerator.exe" (
    echo [错误] 找不到 github-accelerator.exe
    echo 请先运行 cargo build --release
    pause
    exit /b 1
)

REM 直接启动原生窗口程序（无命令行窗口、无浏览器、无网页服务）
start "" "github-accelerator.exe"
