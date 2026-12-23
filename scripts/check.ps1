#!/usr/bin/env pwsh
# Run the same offline verification gates as the CI `check` job on Windows.
# Usage: pwsh -File scripts/check.ps1 [-SkipDoc] [-SkipTests]
param(
    [switch]$SkipDoc,
    [switch]$SkipTests
)

$ErrorActionPreference = "Continue"

function Ensure-Cargo {
    if (Get-Command cargo -ErrorAction SilentlyContinue) {
        return
    }
    $cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
    if (Test-Path (Join-Path $cargoBin "cargo.exe")) {
        $env:PATH = "$cargoBin;$env:PATH"
        return
    }
    Write-Host "error: cargo not found on PATH; install Rust or add $cargoBin to PATH" -ForegroundColor Red
    exit 1
}

function Invoke-CargoStep {
    param(
        [string]$Label,
        [string[]]$Arguments
    )
    Write-Host "==> $Label"
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) {
        Write-Host "error: $Label failed with exit code $LASTEXITCODE" -ForegroundColor Red
        exit $LASTEXITCODE
    }
}

Ensure-Cargo
Invoke-CargoStep "cargo fmt --check" @("fmt", "--check")
Invoke-CargoStep "cargo clippy" @("clippy", "--all-targets", "--locked", "--", "-D", "warnings")

if (-not $SkipDoc) {
    $previousRustdocflags = $env:RUSTDOCFLAGS
    try {
        $env:RUSTDOCFLAGS = "-D warnings"
        Invoke-CargoStep "cargo doc" @("doc", "--no-deps", "--locked")
    }
    finally {
        if ($null -eq $previousRustdocflags) {
            Remove-Item Env:RUSTDOCFLAGS -ErrorAction SilentlyContinue
        }
        else {
            $env:RUSTDOCFLAGS = $previousRustdocflags
        }
    }
}

if (-not $SkipTests) {
    Invoke-CargoStep "cargo test" @("test", "--locked")
}

Write-Host "all verification checks passed"
