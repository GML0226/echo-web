# 打包：release 构建 → Inno Setup 编译 → dist/Echo-Setup-<版本>.exe
# 用法：powershell -NoProfile -File scripts/package.ps1
# 前置条件：Inno Setup 6.3+（winget install JRSoftware.InnoSetup）。详见 installer/README.md。

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

# ---- 1. 从根 Cargo.toml 的 [workspace.package] 读版本号
$version = $null
$inSection = $false
foreach ($line in Get-Content (Join-Path $root 'Cargo.toml') -Encoding UTF8) {
    $t = $line.Trim()
    if ($t -match '^\[.*\]$') { $inSection = ($t -eq '[workspace.package]'); continue }
    if ($inSection -and $t -match '^version\s*=\s*"([^"]+)"') { $version = $Matches[1]; break }
}
if (-not $version) {
    Write-Host '错误：没能从 Cargo.toml 的 [workspace.package] 读到 version' -ForegroundColor Red
    exit 1
}
Write-Host "==> Echo $version" -ForegroundColor Cyan

# ---- 2. 找 ISCC.exe（先找，避免白白构建一遍）
$candidates = @(
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
)
$iscc = $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) {
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($cmd) { $iscc = $cmd.Source }
}
if (-not $iscc) {
    Write-Host '错误：没有找到 Inno Setup 6 的 ISCC.exe。请先安装：' -ForegroundColor Red
    Write-Host '    winget install JRSoftware.InnoSetup'
    exit 1
}
Write-Host "    ISCC: $iscc"

# ---- 3. release 构建
Write-Host '==> cargo build --release' -ForegroundColor Cyan
& cargo build --release -p echo-daemon -p echo-ui
if ($LASTEXITCODE -ne 0) {
    Write-Host "FAILED: cargo build (exit $LASTEXITCODE)" -ForegroundColor Red
    exit $LASTEXITCODE
}

$exes = @('EchoDaemon.exe', 'Echo.exe') | ForEach-Object { Join-Path $root "target\release\$_" }
foreach ($exe in $exes) {
    if (-not (Test-Path $exe)) {
        Write-Host "错误：构建产物不存在：$exe" -ForegroundColor Red
        exit 1
    }
}

# ---- 4. 编译安装包（OutputDir 在 echo.iss 里写成 ..\dist）
Write-Host '==> ISCC installer\echo.iss' -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path (Join-Path $root 'dist') | Out-Null
& $iscc /Qp "/DAppVersion=$version" (Join-Path $root 'installer\echo.iss')
if ($LASTEXITCODE -ne 0) {
    Write-Host "FAILED: ISCC (exit $LASTEXITCODE)" -ForegroundColor Red
    exit $LASTEXITCODE
}

$setup = Join-Path $root "dist\Echo-Setup-$version.exe"
if (-not (Test-Path $setup)) {
    Write-Host "错误：没有找到输出文件 $setup" -ForegroundColor Red
    exit 1
}

# ---- 5. 体积汇总（记录到 docs/perf.md）
function Format-Size([long]$bytes) {
    if ($bytes -ge 1MB) { '{0:N2} MB' -f ($bytes / 1MB) } else { '{0:N0} KB' -f ($bytes / 1KB) }
}
Write-Host ''
Write-Host '==> 完成' -ForegroundColor Green
foreach ($f in $exes + $setup) {
    $item = Get-Item $f
    Write-Host ('    {0,-28} {1,12}' -f $item.Name, (Format-Size $item.Length))
}
exit 0
