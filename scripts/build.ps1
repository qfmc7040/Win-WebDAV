#requires -Version 5.1
<#
WinWebDAV release build script (t3 skeleton).
- Runs: cargo build --workspace --release
- On success only: copies target\release\WinWebDAV.exe and
  target\release\winwebdav-cli.exe to dist\.
- Any failure exits non-zero and leaves dist untouched (never copies stale artifacts).
The user-level toolchain lives in %USERPROFILE%\.cargo\bin; PATH is not modified.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path -LiteralPath $cargo -PathType Leaf)) {
    $cargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
    if ($null -eq $cargoCmd) {
        [Console]::Error.WriteLine('ERROR: cargo not found. Install the user-level Rust toolchain first.')
        exit 1
    }
    $cargo = $cargoCmd.Source
}

Push-Location -LiteralPath $root
try {
    & $cargo build --workspace --release
    $buildExit = $LASTEXITCODE
    if ($buildExit -ne 0) {
        [Console]::Error.WriteLine("ERROR: cargo build --release failed (exit $buildExit); dist was not updated.")
        exit $buildExit
    }

    $artifacts = @(
        @{ Name = 'WinWebDAV.exe'; Source = Join-Path $root 'target\release\WinWebDAV.exe' },
        @{ Name = 'winwebdav-cli.exe'; Source = Join-Path $root 'target\release\winwebdav-cli.exe' }
    )

    foreach ($a in $artifacts) {
        if (-not (Test-Path -LiteralPath $a.Source -PathType Leaf)) {
            [Console]::Error.WriteLine("ERROR: expected build artifact missing: $($a.Source)")
            exit 1
        }
    }

    $dist = Join-Path $root 'dist'
    if (-not (Test-Path -LiteralPath $dist -PathType Container)) {
        New-Item -ItemType Directory -Path $dist | Out-Null
    }

    foreach ($a in $artifacts) {
        $dest = Join-Path $dist $a.Name
        Copy-Item -LiteralPath $a.Source -Destination $dest -Force
        if (-not (Test-Path -LiteralPath $dest -PathType Leaf)) {
            [Console]::Error.WriteLine("ERROR: failed to copy artifact: $dest")
            exit 1
        }
        Write-Host ("copied {0} -> {1}" -f $a.Source, $dest)
    }

    Write-Host 'Build succeeded. dist artifacts are ready.'
    exit 0
}
finally {
    Pop-Location
}
