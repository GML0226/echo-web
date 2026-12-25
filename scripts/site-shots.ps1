# 为官网生成真实界面截图：用演示数据（不碰正式数据），浅色和深色各一套，2 倍分辨率。
#
# 用法：
#   powershell -NoProfile -File scripts/site-shots.ps1           # 重新生成演示数据并截图
#   powershell -NoProfile -File scripts/site-shots.ps1 -NoSeed   # 直接用上次的演示数据
#
# 输出：website/src/assets/shots/{light,dark}/<页面>.png

param(
    [switch]$NoSeed,
    [string]$Data = (Join-Path $env:LOCALAPPDATA 'Echo-demo'),
    [string]$Scale = '2'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $NoSeed) {
    & powershell -NoProfile -File (Join-Path $PSScriptRoot 'demo.ps1') -Out $Data -NoLaunch
    if ($LASTEXITCODE -ne 0) { throw "demo.ps1 failed (exit $LASTEXITCODE)" }
}

Write-Host '==> build Echo.exe (debug)' -ForegroundColor Cyan
& cargo build -q -p echo-ui
if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit $LASTEXITCODE)" }

$exe = Join-Path $root 'target\debug\Echo.exe'
$pages = 'home,screen,keyboard,notifications,settings,achievements,report'
$env:ECHO_NO_DAEMON = '1'  # 演示数据不需要后台记录
$env:ECHO_DATA_DIR = $Data

foreach ($mode in 'light', 'dark') {
    $out = Join-Path $root "website\src\assets\shots\$mode"
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    $snapArgs = @('--snapshot', $out, '--scale', $Scale, '--pages', $pages, '--daemon-ok')
    if ($mode -eq 'dark') { $snapArgs += '--dark' }
    Write-Host "==> snapshot ($mode)" -ForegroundColor Cyan
    & $exe @snapArgs
    if ($LASTEXITCODE -ne 0) { throw "snapshot $mode failed (exit $LASTEXITCODE)" }
}

# 周报卡片（报告与成就模块的横向卡片墙）：用出图子进程渲染真实卡片，2 倍分辨率
$week = '2026-11-30'
foreach ($mode in 'light', 'dark') {
    $out = Join-Path $root "website\src\assets\reports\$mode"
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    Write-Host "==> report cards ($mode)" -ForegroundColor Cyan
    for ($i = 0; $i -lt 8; $i++) {
        $renderArgs = @('--render-report', 'week', $week, (Join-Path $out "week-$i.png"), '--index', "$i")
        if ($mode -eq 'dark') { $renderArgs += '--dark' }
        & $exe @renderArgs
        if ($LASTEXITCODE -ne 0) { throw "render-report $mode $i failed (exit $LASTEXITCODE)" }
    }
}
