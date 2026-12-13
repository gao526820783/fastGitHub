@echo off
chcp 65001 >nul
cd /d "%~dp0"

REM ============================================================
REM  生成本地根 CA 与 GitHub 域名服务器证书
REM  仅在证书不存在或已过期时需要重新执行。
REM  根 CA 需安装进系统受信任根存储，浏览器才会接受 MITM 证书。
REM ============================================================

set "OPENSSL=C:\Program Files\Git\usr\bin\openssl.exe"

if not exist "%OPENSSL%" (
    echo [错误] 找不到 openssl：%OPENSSL%
    echo 请安装 Git for Windows，或改用其他 openssl 路径。
    pause
    exit /b 1
)

if exist ca.crt if exist server.crt if exist server.key (
    echo 证书已存在，无需重新生成。
    echo 如需强制重新生成，请先删除 ca.crt / server.crt / server.key。
    pause
    exit /b 0
)

echo [1/3] 生成根 CA...
"%OPENSSL%" req -x509 -newkey rsa:2048 -keyout ca.key -out ca.crt -days 3650 -nodes -config openssl.cnf -extensions v3_ca
if errorlevel 1 ( echo [错误] 根 CA 生成失败 & pause & exit /b 1 )

echo [2/3] 生成服务器证书请求...
"%OPENSSL%" req -newkey rsa:2048 -keyout server.key -out server.csr -nodes -config openssl.cnf
if errorlevel 1 ( echo [错误] 服务器密钥生成失败 & pause & exit /b 1 )

echo [3/3] 用根 CA 签发服务器证书...
"%OPENSSL%" x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial -out server.crt -days 825 -sha256 -extfile openssl.cnf -extensions v3_server
if errorlevel 1 ( echo [错误] 服务器证书签发失败 & pause & exit /b 1 )

echo.
echo 校验证书链...
"%OPENSSL%" verify -CAfile ca.crt server.crt
if errorlevel 1 ( echo [错误] 证书链校验失败 & pause & exit /b 1 )

echo.
echo 完成。证书位于：%~dp0
echo   ca.crt      根证书（需安装进受信任根存储）
echo   server.crt  服务器证书（nginx 使用）
echo   server.key  服务器私钥（nginx 使用）
pause
