$ErrorActionPreference='Stop'
$root=(Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
try {
    Write-Host "恢复检查点：$(Get-Date -Format o)"
    git status --short --branch
    if (Get-Process -Name 'BiostarLedControl*' -ErrorAction SilentlyContinue) { Write-Host '检测到现有 Biostar 进程，未触碰。' }
    cargo fmt --all -- --check
    cargo test --workspace --locked --offline
    Write-Host '离线恢复检查通过。接下来按 CONTINUATION.md 继续。'
} finally { Pop-Location }
