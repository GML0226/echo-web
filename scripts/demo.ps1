# 生成演示数据并用它启动界面，用来测试周报 / 月报、成就、日历、热力图等需要长期数据的页面。
#
# 数据写在独立目录（默认 %LOCALAPPDATA%\Echo-demo），不碰正式数据；界面通过 ECHO_DATA_DIR 指向它，
# 管道和单实例 Mutex 也随之带上后缀，所以可以和正式的 Echo 同时开着，互不影响。
#
# 用法：
#   powershell -NoProfile -File scripts/demo.ps1                 # 重新生成 200 天数据并启动界面
#   powershell -NoProfile -File scripts/demo.ps1 -Days 400       # 生成更长的历史
#   powershell -NoProfile -File scripts/demo.ps1 -NoSeed         # 不重新生成，直接打开上次的演示数据
#   powershell -NoProfile -File scripts/demo.ps1 -NoLaunch       # 只生成，不启动
# 清理：删除 %LOCALAPPDATA%\Echo-demo 整个目录即可。

param(
    [int]$Days = 200,
    [string]$Out = (Join-Path $env:LOCALAPPDATA 'Echo-demo'),
    [switch]$NoSeed,
    [switch]$NoLaunch
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Invoke-Cargo([string[]]$CargoArgs) {
    & cargo @CargoArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo $($CargoArgs -join ' ') failed (exit $LASTEXITCODE)" }
}

if (-not $NoSeed) {
    Write-Host '==> build demo_data' -ForegroundColor Cyan
    Invoke-Cargo @('build', '-q', '-p', 'echo-core', '--example', 'demo_data')
    $seed = Join-Path $root 'target\debug\examples\demo_data.exe'

    # 本机装了的应用提取 32px 图标，让演示数据里的应用带真实图标；没装的界面会显示首字母
    Write-Host '==> extract app icons' -ForegroundColor Cyan
    $icons = Join-Path $Out 'cache\demo-icons'
    New-Item -ItemType Directory -Force -Path $icons | Out-Null
    Add-Type -AssemblyName System.Drawing
    foreach ($line in (& $seed --print-paths)) {
        $exe, $path = $line -split "`t", 2
        try {
            $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($path)
            $bmp = $icon.ToBitmap()
            $bmp.Save((Join-Path $icons "$exe.png"), [System.Drawing.Imaging.ImageFormat]::Png)
            $bmp.Dispose(); $icon.Dispose()
        } catch {
            Write-Host "    skip icon: $exe" -ForegroundColor DarkGray
        }
    }

    Write-Host '==> seed demo database' -ForegroundColor Cyan
    & $seed --out $Out --days $Days --icons $icons --force
    if ($LASTEXITCODE -ne 0) { throw "demo_data failed (exit $LASTEXITCODE)" }
}

if (-not $NoLaunch) {
    Write-Host '==> build Echo.exe' -ForegroundColor Cyan
    Invoke-Cargo @('build', '-q', '-p', 'echo-ui')
    $env:ECHO_NO_DAEMON = '1'  # 只看演示数据，不自动启动后台记录
    $env:ECHO_DATA_DIR = $Out
    Start-Process (Join-Path $root 'target\debug\Echo.exe')
    Write-Host "Echo (demo) started with ECHO_DATA_DIR=$Out" -ForegroundColor Green
}
