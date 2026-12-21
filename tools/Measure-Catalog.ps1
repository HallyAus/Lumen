#Requires -Version 7.0
<#
.SYNOPSIS
    Compare the working tree's directory operations with commit 8da9805.
.DESCRIPTION
    From a Windows checkout with Git history and cached Rust dependencies,
    run .\tools\Measure-Catalog.ps1 in PowerShell 7. Add -CheckOnly to
    compile check both implementations without running any benchmarks.
    See tools/Catalog-benchmark.md for what these measurements cover.
#>
[CmdletBinding()]
param([switch]$CheckOnly)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$revision = '8da9805714dedbaac2373453b12669f57a8a71ff'
$blob = 'abc379160f9362f0f5bc62e61bdbd3608e4b8e7c'
$target = Join-Path $root 'target'
$evidence = Join-Path $root 'evidence'
$stage = Join-Path $target ('catalog-source-' + [guid]::NewGuid().ToString('N'))
$owned = $false
Push-Location -LiteralPath $root
try {
    foreach ($dir in @($target, $evidence)) {
        if (-not (Test-Path -LiteralPath $dir)) {
            [void][IO.Directory]::CreateDirectory($dir)
        }
        $item = Get-Item -Force -LiteralPath $dir
        if (-not $item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Expected a regular directory at $dir"
        }
    }
    $source = git show "$($revision):src/catalog.rs"
    if ($LASTEXITCODE -ne 0) { throw 'The local Git history must contain commit 8da9805.' }
    New-Item -ItemType Directory -Path $stage | Out-Null
    $owned = $true
    $baseline = Join-Path $stage 'catalog-baseline.rs'
    [IO.File]::WriteAllText($baseline, ($source -join [char]10) + [char]10)
    $actual = git hash-object --no-filters -- $baseline
    if ($LASTEXITCODE -ne 0 -or $actual -cne $blob) { throw 'Baseline source did not match the Git blob.' }

    # Share the release dependencies and lockfile without adding a benchmark
    # binary, test flag or runtime dependency to the application package.
    $manifest = Join-Path $stage 'Cargo.toml'
    $contents = [IO.File]::ReadAllText((Join-Path $root 'Cargo.toml'))
    $contents += @'

[workspace]

[[bin]]
name = "lumen-catalog-bench"
path = "../../tools/catalog-bench.rs"
'@
    [IO.File]::WriteAllText($manifest, $contents)
    [IO.File]::Copy((Join-Path $root 'Cargo.lock'), (Join-Path $stage 'Cargo.lock'))

    $operation = if ($CheckOnly) { 'check' } else { 'run' }
    cargo $operation --release --offline --locked --manifest-path $manifest --target-dir $target --bin lumen-catalog-bench
    if ($LASTEXITCODE -ne 0) { throw 'The catalog benchmark or its correctness checks failed.' }
} finally {
    if ($owned) {
        foreach ($name in @('catalog-baseline.rs', 'Cargo.lock', 'Cargo.toml')) {
            [IO.File]::Delete((Join-Path $stage $name))
        }
        [IO.Directory]::Delete($stage, $false)
    }
    Pop-Location
}
