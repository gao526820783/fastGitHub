@echo off
chcp 65001 >nul
title GitHub 加速助手
cd /d "%~dp0"

echo 正在启动 GitHub 加速助手...
echo.

REM 检查 exe 是否存在
if not exist "github-accelerator.exe" (
    echo [错误] 找不到 github-accelerator.exe
    echo 请先运行 cargo build --release
    echo 编译产物位于 target\release\github-accelerator.exe
    pause
    exit /b 1
)

start "" "github-accelerator.exe"
echo 已启动，浏览器将自动打开控制面板。
echo 如未自动打开，请访问 http://127.0.0.1:17890
timeout /t 3 >nul
