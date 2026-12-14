@echo off
chcp 65001 >nul
cd /d "%~dp0"

echo ============================================
echo   浏览器加速由主程序管理
echo ============================================
echo.
echo 关闭主程序时会自动还原：系统 PAC、Git 代理、hosts 里的 MITM 记录与根证书。
echo.
echo 如果上次是异常退出（进程被强杀、UAC 被拒），系统里可能还留着指向已停止服务的配置：
echo 请运行主程序，首页会提示「检测到上次没有清理干净的配置」，点「一键清理残留」即可。
echo.

if not exist "github-accelerator.exe" (
    echo [错误] 找不到 github-accelerator.exe
    pause
    exit /b 1
)

start "" "github-accelerator.exe"
pause
