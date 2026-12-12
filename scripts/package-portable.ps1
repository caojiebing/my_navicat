param(
    [string]$Executable = (Join-Path $PSScriptRoot '../src-tauri/target/release/datapilot.exe'),
    [string]$Destination = (Join-Path $PSScriptRoot '../artifacts')
)

$ErrorActionPreference = 'Stop'
$source = (Resolve-Path -LiteralPath $Executable).Path
$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../src-tauri/tauri.conf.json') -Raw | ConvertFrom-Json
$name = "DataPilot_$($manifest.version)_x64-portable"
New-Item -ItemType Directory -Force -Path $Destination | Out-Null
$zip = Join-Path $Destination "$name.zip"
$folder = Join-Path $Destination $name
if ((Test-Path -LiteralPath $zip) -or (Test-Path -LiteralPath $folder)) {
    throw "Portable package already exists in $Destination."
}

New-Item -ItemType Directory -Path $folder | Out-Null
Copy-Item -LiteralPath $source -Destination (Join-Path $folder 'DataPilot.exe')
New-Item -ItemType File -Path (Join-Path $folder 'DataPilot.portable') | Out-Null
@'
DataPilot Windows x64 便携版

先解压，再双击 DataPilot.exe。请保留同目录中的 DataPilot.portable。
连接配置、界面设置和加密查询库保存在同目录的 DataPilot.data 中。查询库绑定 Windows 用户，请单独导出需要迁移的 SQL。定时逻辑备份位于该目录的 backups 子目录，包含明文数据。
已保存的密码由当前 Windows 用户的凭据管理器保管；迁移到另一台电脑后需重新输入。
如果系统缺少 Microsoft Edge WebView2 Runtime，请使用 DataPilot 安装版补装。
'@ | Set-Content -Encoding utf8 -LiteralPath (Join-Path $folder '使用说明.txt')

Compress-Archive -LiteralPath $folder -DestinationPath $zip
Get-Item -LiteralPath $zip
