#Requires -Version 7.0
<#
.SYNOPSIS
    Test and package Lumen for Windows x64 using cached dependencies.
.DESCRIPTION
    From a checkout with the pinned Rust toolchain, Windows SDK and Python 3.10
    or later, run .\tools\Build-Public.ps1. The output is a ZIP with dependency
    notices and a separate SHA256SUMS.txt under dist\public. Nothing is published.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $IsWindows -or [string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
    throw 'Use a Windows account with a local user profile.'
}
$previousTarget = $env:CARGO_TARGET_DIR
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location -LiteralPath $root
try {
    $env:CARGO_TARGET_DIR = Join-Path $root 'target\public'
    $env:CARGO_ENCODED_RUSTFLAGS = @(
        "--remap-path-prefix=$env:USERPROFILE=/user"
        "--remap-path-prefix=$root=/lumen"
    ) -join [char]31

    cargo test --release --offline --locked
    if ($LASTEXITCODE -ne 0) { throw 'Release tests failed.' }
    cargo build --release --offline --locked
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
    python -B .\tools\package.py --public
    if ($LASTEXITCODE -ne 0) { throw 'Public package validation failed.' }

    $zip = Join-Path $root 'dist\public\Lumen-Windows-x64.zip'
    $sums = Join-Path $root 'dist\public\SHA256SUMS.txt'
    $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
    if ((Get-Content -LiteralPath $sums -Raw).TrimEnd() -cne "$digest  Lumen-Windows-x64.zip") {
        throw 'ZIP checksum verification failed.'
    }
    Write-Output 'Ready in dist\public\Lumen-Windows-x64.zip and dist\public\SHA256SUMS.txt'
} finally {
    $env:CARGO_TARGET_DIR = $previousTarget
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    Pop-Location
}
