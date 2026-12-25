# 依次运行 fmt --check、clippy（-D warnings）、test；任何一步失败即以非 0 退出。
# 用法：powershell -NoProfile -File scripts/check.ps1

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

function Invoke-Step([string]$Name, [string[]]$CargoArgs) {
    Write-Host "==> $Name" -ForegroundColor Cyan
    & cargo @CargoArgs
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $Name (exit $LASTEXITCODE)" -ForegroundColor Red
        exit $LASTEXITCODE
    }
}

Invoke-Step 'cargo fmt --check' @('fmt', '--all', '--', '--check')
Invoke-Step 'cargo clippy' @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings')
Invoke-Step 'cargo test' @('test', '--workspace')

Write-Host 'All checks passed.' -ForegroundColor Green
exit 0
