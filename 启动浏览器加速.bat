@echo off
chcp 65001 >nul
cd /d "%~dp0"

echo ============================================
echo   GitHub 浏览器加速（nginx 无 SNI 反代）
echo ============================================
echo.

REM 检查 nginx
if not exist "nginx\nginx.exe" (
    echo [错误] 找不到 nginx\nginx.exe
    pause
    exit /b 1
)

REM 启动 nginx（如果没在跑）
netstat -ano | findstr ":17894" | findstr LISTENING >nul
if errorlevel 1 (
    echo 启动 nginx 反代...
    start "nginx-nosni" /MIN nginx\nginx.exe -p "%~dp0nginx" -c conf/nosni.conf
    timeout /t 2 /nobreak >nul
) else (
    echo nginx 已在运行，跳过
)

echo.
echo 已启动。访问地址：
echo   http://127.0.0.1:17894/https://github.com/owner/repo
echo.
echo 上游 IP 故障转移由 nginx upstream 内置处理，无需守护进程。
echo 停止服务请运行：停止浏览器加速.bat
echo.
timeout /t 3 /nobreak >nul
