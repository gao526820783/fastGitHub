//! 智能 Git 重试脚本生成器
use crate::utils::get_state_dir;
use std::path::PathBuf;

const BAT_CONTENT: &str = r#"@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion
REM GitHub 智能拉取脚本 - 自动重试 + 代理切换
set MAX_RETRY=5
set COUNT=0

:retry
set /a COUNT+=1
echo.
echo ===== 第 !COUNT! 次尝试 (.git pull) =====
git pull %*
if !ERRORLEVEL! EQU 0 (
    echo [成功] 拉取完成
    exit /b 0
)
if !COUNT! GEQ %MAX_RETRY% (
    echo [失败] 已重试 !COUNT! 次，仍无法拉取
    echo 建议：运行 GitHub 加速助手进行一键加速
    exit /b 1
)
echo [重试] 等待 3 秒后重试...
ping -n 4 127.0.0.1 >nul
goto retry
"#;

const PUSH_BAT: &str = r#"@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion
REM GitHub 智能推送脚本 - 自动重试
set MAX_RETRY=5
set COUNT=0

:retry
set /a COUNT+=1
echo.
echo ===== 第 !COUNT! 次尝试 (git push) =====
git push %*
if !ERRORLEVEL! EQU 0 (
    echo [成功] 推送完成
    exit /b 0
)
if !COUNT! GEQ %MAX_RETRY% (
    echo [失败] 已重试 !COUNT! 次，仍无法推送
    echo 建议：运行 GitHub 加速助手进行一键加速
    exit /b 1
)
echo [重试] 等待 3 秒后重试...
ping -n 4 127.0.0.1 >nul
goto retry
"#;

const PS1_CONTENT: &str = r#"# GitHub 智能拉取/推送 PowerShell 函数
# 用法：将以下内容添加到 $PROFILE
function gpull {
    param([Parameter(ValueFromRemainingArguments=$true)]$Args)
    $max = 5
    for ($i = 1; $i -le $max; $i++) {
        Write-Host "===== 第 $i 次尝试 (git pull) ====="
        git pull @Args
        if ($LASTEXITCODE -eq 0) { Write-Host "[成功] 拉取完成"; return }
        if ($i -lt $max) { Start-Sleep -Seconds 3 }
    }
    Write-Host "[失败] 已重试 $max 次，仍无法拉取" -ForegroundColor Red
    # 结尾只是 Write-Host 时 $? 仍为 True、$LASTEXITCODE 仍是上一次 git 的值，
    # 调用方判断不出失败；显式写入非零退出码
    $global:LASTEXITCODE = 1
}
function gpush {
    param([Parameter(ValueFromRemainingArguments=$true)]$Args)
    $max = 5
    for ($i = 1; $i -le $max; $i++) {
        Write-Host "===== 第 $i 次尝试 (git push) ====="
        git push @Args
        if ($LASTEXITCODE -eq 0) { Write-Host "[成功] 推送完成"; return }
        if ($i -lt $max) { Start-Sleep -Seconds 3 }
    }
    Write-Host "[失败] 已重试 $max 次，仍无法推送" -ForegroundColor Red
    $global:LASTEXITCODE = 1
}
"#;

pub fn generate() -> Result<String, String> {
    // 写到状态目录而不是 exe 目录：程序装在只读位置时也要能生成
    let dir: PathBuf = get_state_dir().join("scripts");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("gpull.bat"), BAT_CONTENT).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("gpush.bat"), PUSH_BAT).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("git-retry.ps1"), PS1_CONTENT).map_err(|e| e.to_string())?;
    Ok(format!("智能重试脚本已生成到: {}", dir.display()))
}
