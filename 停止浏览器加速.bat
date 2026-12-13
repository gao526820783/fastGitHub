@echo off
chcp 65001 >nul
cd /d "%~dp0"

echo 正在停止 nginx 反代...
nginx\nginx.exe -p "%~dp0nginx" -c conf/nosni.conf -s quit 2>nul

echo 正在停止 IP 守护...
powershell -NoProfile -Command "Get-CimInstance Win32_Process -Filter \"Name='pythonw.exe' OR Name='python.exe'\" | Where-Object { $_.CommandLine -like '*ip_watch.py*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }" 2>nul

echo.
echo 已停止。确认端口状态：
netstat -ano | findstr ":17894" | findstr LISTENING || echo   17894 已释放
echo.
pause
