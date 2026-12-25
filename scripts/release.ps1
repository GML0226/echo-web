# 准备发版：改版本号 → 更新 Cargo.lock → 提交 → 打标签。不会推送，推送后 GitHub Actions 自动打包发布。
# 用法：powershell -NoProfile -File scripts/release.ps1 0.2.0

param([Parameter(Mandatory = $true)][string]$Version)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$Version = $Version -replace '^v', ''
if ($Version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$') {
    Write-Host "版本号格式不对：$Version（例如 0.2.0 或 0.2.0-beta.1）" -ForegroundColor Red
    exit 1
}
if (git status --porcelain) {
    Write-Host '工作区有未提交的改动，请先提交或暂存' -ForegroundColor Red
    exit 1
}

# 只替换 [workspace.package] 里的 version
$path = Join-Path $root 'Cargo.toml'
$lines = [System.IO.File]::ReadAllLines($path)
$inSection = $false
for ($i = 0; $i -lt $lines.Length; $i++) {
    $t = $lines[$i].Trim()
    if ($t -match '^\[.*\]$') { $inSection = ($t -eq '[workspace.package]'); continue }
    if ($inSection -and $t -match '^version\s*=') { $lines[$i] = "version = `"$Version`""; break }
}
[System.IO.File]::WriteAllLines($path, $lines, (New-Object System.Text.UTF8Encoding $false))

& cargo update --workspace --offline
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

git add Cargo.toml Cargo.lock
git commit -m "chore(release): v$Version"
git tag "v$Version"

Write-Host ''
Write-Host "已提交并打好标签 v$Version。确认无误后推送：" -ForegroundColor Green
Write-Host "    git push origin main v$Version"
