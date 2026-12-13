; GitHub 加速助手 - Inno Setup 打包脚本
; 用 Inno Setup 6 编译：ISCC.exe setup.iss
; 输出到 installer\output\GitHubAccelerator-Setup.exe

#define MyAppName "GitHub 加速助手"
#define MyAppVersion "1.0.0"
#define MyAppPublisher "GitHub Accelerator"
#define MyAppURL "https://github.com/gao526820783/fastGitHub"
#define MyAppExeName "github-accelerator.exe"
#define MyAppId "{{A1B2C3D4-E5F6-7890-ABCD-EF1234567890}"

[Setup]
AppId={#MyAppId}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
; 装到用户目录，保证运行时能往 nginx\certs\ 写生成的证书，且无需管理员即可安装
DefaultDirName={localappdata}\GitHubAccelerator
DefaultGroupName={#MyAppName}
OutputDir=output
OutputBaseFilename=GitHubAccelerator-Setup
SetupIconFile=..\assets\icon.ico
Compression=lzma2/max
SolidCompression=yes
; 不请求管理员权限：安装到用户目录、PAC 与 Git 代理无需提权；
; hosts / 根证书由程序在用户主动开启 MITM 时弹 UAC 处理。
PrivilegesRequired=lowest
UninstallDisplayName={#MyAppName} {#MyAppVersion}
UninstallDisplayIcon={app}\{#MyAppExeName}
DisableProgramGroupPage=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

[Languages]
; 该 Inno Setup 安装未附带中文语言包，使用内置英文界面（功能不受影响）
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "快捷方式:"; Flags: unchecked
Name: "startup"; Description: "开机自动启动"; GroupDescription: "快捷方式:"

[Files]
; 主程序（含 --cleanup / --mcp 模式）
Source: "..\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
; nginx 运行时：主程序、MITM 配置、mime.types 都被 mitm.conf 引用
Source: "..\nginx\nginx.exe"; DestDir: "{app}\nginx"; Flags: ignoreversion
Source: "..\nginx\conf\mitm.conf"; DestDir: "{app}\nginx\conf"; Flags: ignoreversion
Source: "..\nginx\conf\mime.types"; DestDir: "{app}\nginx\conf"; Flags: ignoreversion
; 证书模板：程序运行时自动生成 ca/server 证书，只需带 openssl.cnf
Source: "..\nginx\certs\openssl.cnf"; DestDir: "{app}\nginx\certs"; Flags: ignoreversion
; VC++ 运行库（x64）：静默安装，避免对方机器缺 VCRUNTIME140.dll
Source: "vc_redist.x64.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall

[Dirs]
; nginx 运行需要 logs（pid / error log）与 temp；certs 已由文件项创建
Name: "{app}\nginx\logs"
Name: "{app}\nginx\temp"

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"
Name: "{group}\卸载 {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; Tasks: desktopicon
Name: "{userstartup}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: startup

[Run]
; VC++ 运行库静默安装。已有更新版本时安装器会自行跳过，不强制重启。
Filename: "{tmp}\vc_redist.x64.exe"; Parameters: "/install /quiet /norestart"; StatusMsg: "正在安装 VC++ 运行库..."; Flags: waituntilterminated skipifdoesntexist

[UninstallRun]
; 关键：卸载删除文件前，先调用程序完整恢复 hosts / 根证书 / git 代理 / PAC。
; 否则 hosts 里会留下指向 127.0.0.1 的 github.com，而 nginx 已被删除 → 断网。
; 必须在删除文件之前运行（默认次序），并等待完成。
Filename: "{app}\{#MyAppExeName}"; Parameters: "--cleanup"; Flags: waituntilterminated skipifdoesntexist runhidden; RunOnceId: "GitHubAcceleratorCleanup"

[UninstallDelete]
; 清理运行时生成的证书与日志，避免残留私钥
Type: filesandordirs; Name: "{app}\nginx\certs"
Type: filesandordirs; Name: "{app}\nginx\logs"
Type: filesandordirs; Name: "{app}\nginx\temp"

