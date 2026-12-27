#requires -Version 5.1
<#
WinWebDAV installer build script (t8, Inno Setup).
- Production: build installer\WinWebDAV.iss with the real ISCC.exe into a staging directory, verify the result, then copy to dist\WinWebDAV-Setup.exe. Never downloads anything and never modifies vendor\winfsp\winfsp-2.2.26323.msi.
- TestBuild: compiles the same script with SANDBOX_TEST and a workspace-only SandboxRoot; output goes below SandboxRoot\build and is NOT a distributable.
- Every payload is checked against installer\payload-lock.json (size + SHA-256) before ISCC runs.
- PrereleaseSnapshot: for CI prereleases only. Packages the freshly rebuilt dist\WinWebDAV.exe and dist\winwebdav-cli.exe into an unsigned installer written under -OutputDir; all other payloads still match the frozen lock, the rebuilt exe hashes are embedded for post-install verification, and dist frozen artifacts are never overwritten. Mutually exclusive with TestBuild.
#>
[CmdletBinding()]
param(
    [string]$IsccPath = $env:ISCC_PATH,
    [switch]$TestBuild,
    [string]$SandboxRoot,
    [string]$OutputDir,
    [switch]$PrereleaseSnapshot
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$iss = Join-Path $root 'installer\WinWebDAV.iss'
$lockPath = Join-Path $root 'installer\payload-lock.json'

function Get-Sha256([string]$Path) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $fs = [System.IO.File]::OpenRead($Path)
        try { return ([System.BitConverter]::ToString($sha.ComputeHash($fs))).Replace('-', '').ToLowerInvariant() }
        finally { $fs.Dispose() }
    } finally { $sha.Dispose() }
}

function Resolve-Iscc([string]$Requested) {
    $candidates = New-Object System.Collections.Generic.List[string]
    if ($Requested) { $candidates.Add($Requested) }
    if ($env:ISCC_PATH) { $candidates.Add($env:ISCC_PATH) }
    $candidates.Add('E:\Inno Setup 7\ISCC.exe')
    $candidates.Add((Join-Path $env:ProgramFiles 'Inno Setup 7\ISCC.exe'))
    $candidates.Add((Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 7\ISCC.exe'))
    $candidates.Add((Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'))
    $candidates.Add((Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'))
    $candidates.Add((Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 7\ISCC.exe'))
    $candidates.Add((Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'))
    foreach ($c in $candidates) { if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) { return (Resolve-Path -LiteralPath $c).Path } }
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    return $null
}

$iscc = Resolve-Iscc $IsccPath
if (-not $iscc) { [Console]::Error.WriteLine('ERROR: real Inno Setup ISCC.exe not found. Install Inno Setup or pass -IsccPath.'); exit 1 }
if ($TestBuild -and $PrereleaseSnapshot) { [Console]::Error.WriteLine('ERROR: -PrereleaseSnapshot cannot be combined with -TestBuild.'); exit 1 }
if ($PrereleaseSnapshot -and -not $OutputDir) { [Console]::Error.WriteLine('ERROR: -PrereleaseSnapshot requires -OutputDir outside dist.'); exit 1 }
$isccVersion = ((& $iscc --version) | Select-Object -First 1).Trim()
Write-Host "ISCC: $iscc (engine version $isccVersion, $((Get-Item -LiteralPath $iscc).Length) bytes, SHA256 $(Get-Sha256 $iscc))"
if (-not (Test-Path -LiteralPath $iss -PathType Leaf)) { [Console]::Error.WriteLine("ERROR: missing script $iss"); exit 1 }
$lock = Get-Content -LiteralPath $lockPath -Raw -Encoding UTF8 | ConvertFrom-Json
if ($lock.schema -ne 'winwebdav-installer-payload-lock/1' -or $lock.product -ne 'WinWebDAV' -or $lock.version -ne '0.2.0') { [Console]::Error.WriteLine('ERROR: unexpected payload lock schema/product/version.'); exit 1 }
$officialMsi = '36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19'
if ($lock.officialWinFspMsi.sha256 -ne $officialMsi -or $lock.officialWinFspMsi.size -ne 2220032) { [Console]::Error.WriteLine('ERROR: official WinFsp MSI lock constant changed.'); exit 1 }
$frozen = @{ 'WinWebDAV.exe' = '7926107e74ae455cc187f7df46d9dad966ebc9781416b1ea3e4363790dbab758'; 'winwebdav-cli.exe' = 'fa4789b210430c6bd9b49a157af1e995ca9428778f6772f18da08d3127fe59c3' }
$validatedExeHashes = @{}
foreach ($p in $lock.payloads) {
    $src = Join-Path $root ($p.source.Replace('/', '\'))
    if (-not (Test-Path -LiteralPath $src -PathType Leaf)) { [Console]::Error.WriteLine("ERROR: missing payload source: $src"); exit 1 }
    $len = (Get-Item -LiteralPath $src).Length
    $hash = Get-Sha256 $src
    if ($PrereleaseSnapshot -and ($p.role -eq 'app-exe' -or $p.role -eq 'cli-exe')) {
        if ($len -le 0) { [Console]::Error.WriteLine("ERROR: empty rebuilt executable: $($p.source)"); exit 1 }
        $validatedExeHashes[$p.relativePath] = $hash
        Write-Host ("payload CI-BUILD {0,-22} {1,9} {2}  {3}" -f $p.role, $len, $hash, $p.source)
        continue
    }
    if ($len -ne [long]$p.size -or $hash -ne $p.sha256) { [Console]::Error.WriteLine("ERROR: payload mismatch $($p.source): size=$len sha256=$hash expected size=$($p.size) sha256=$($p.sha256)"); exit 1 }
    if ($p.role -eq 'official-winfsp-msi' -and ($hash -ne $officialMsi -or $len -ne 2220032)) { [Console]::Error.WriteLine('ERROR: official WinFsp MSI is not the frozen original.'); exit 1 }
    if ($frozen.ContainsKey($p.relativePath) -and $hash -ne $frozen[$p.relativePath]) { [Console]::Error.WriteLine("ERROR: $($p.relativePath) is not the frozen 0.2.0 release binary."); exit 1 }
    if ($p.role -eq 'app-exe' -or $p.role -eq 'cli-exe') { $validatedExeHashes[$p.relativePath] = $hash }
    Write-Host ("payload OK {0,-22} {1,9} {2}  {3}" -f $p.role, $len, $hash, $p.source)
}
foreach ($name in @('WinWebDAV.exe', 'winwebdav-cli.exe')) {
    if (-not $validatedExeHashes.ContainsKey($name)) { [Console]::Error.WriteLine("ERROR: payload lock is missing the $name verdict."); exit 1 }
}

$buildRoot = Join-Path $root 'target\t8-inno-build'
if (-not (Test-Path -LiteralPath $buildRoot)) { New-Item -ItemType Directory -Path $buildRoot | Out-Null }
$isccArgs = New-Object System.Collections.Generic.List[string]
if ($TestBuild) {
    if (-not $SandboxRoot) { $SandboxRoot = Join-Path $root 'target\t8-inno-sandbox' }
    if (-not [System.IO.Path]::IsPathRooted($SandboxRoot)) { $SandboxRoot = Join-Path $root $SandboxRoot }
    $SandboxRoot = [System.IO.Path]::GetFullPath($SandboxRoot).TrimEnd('\')
    if ($SandboxRoot -notlike (Join-Path $root 'target') + '\*') { [Console]::Error.WriteLine("ERROR: -TestBuild SandboxRoot must be below $root\target: $SandboxRoot"); exit 1 }
    $stage = Join-Path $SandboxRoot 'build'
    $sandboxDefines = Join-Path $buildRoot 'sandbox-defines.iss'
    $line = '#define SandboxRoot "' + $SandboxRoot.Replace('\', '\\').Replace('"', '\"') + '"'
    [System.IO.File]::WriteAllText($sandboxDefines, $line + "`r`n", (New-Object System.Text.UTF8Encoding($false)))
    $isccArgs.Add('--include=' + $sandboxDefines)
    $isccArgs.Add('--define=SANDBOX_TEST=1')
    Write-Host "TEST BUILD ONLY: sandbox root = $SandboxRoot (not written to dist)"
} else {
    if ($SandboxRoot) { [Console]::Error.WriteLine('ERROR: -SandboxRoot is only valid with -TestBuild.'); exit 1 }
    $stage = Join-Path $buildRoot 'out'
}
if ($OutputDir) {
    if (-not [System.IO.Path]::IsPathRooted($OutputDir)) { $OutputDir = Join-Path $root $OutputDir }
    $stage = [System.IO.Path]::GetFullPath($OutputDir)
}
$frozenDistDir = [System.IO.Path]::GetFullPath((Join-Path $root 'dist'))
if ($PrereleaseSnapshot -and ($stage -eq $frozenDistDir -or $stage.StartsWith($frozenDistDir + '\', [System.StringComparison]::OrdinalIgnoreCase))) { [Console]::Error.WriteLine('ERROR: -PrereleaseSnapshot output must be outside dist.'); exit 1 }
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Path $stage | Out-Null
$isccArgs.Add('--output-dir=' + $stage)
$isccArgs.Add('--no-ide-signtools')
# Embed the executable hashes actually validated/collected above for post-install verification.
# Production keeps the frozen hashes; prerelease snapshots embed the executables rebuilt for this CI commit.
$isccArgs.Add('--define=AppExeSha256=' + $validatedExeHashes['WinWebDAV.exe'])
$isccArgs.Add('--define=CliExeSha256=' + $validatedExeHashes['winwebdav-cli.exe'])
$isccArgs.Add($iss)
$logPath = Join-Path $buildRoot ($(if ($TestBuild) { 'iscc-test.log' } else { 'iscc-production.log' }))
Write-Host "Running: \"$iscc\" $($isccArgs -join ' ')"
$oldEap = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try { $output = & $iscc @isccArgs 2>&1 } finally { $ErrorActionPreference = $oldEap }
$compileExit = $LASTEXITCODE
$output | ForEach-Object { Write-Host $_ }
[System.IO.File]::WriteAllLines($logPath, [string[]]($output | ForEach-Object { [string]$_ }), (New-Object System.Text.UTF8Encoding($false)))
if ($compileExit -ne 0) { [Console]::Error.WriteLine("ERROR: ISCC failed with exit code $compileExit; dist was not updated."); exit $compileExit }
$outName = if ($TestBuild) { 'WinWebDAV-Setup-sandbox.exe' } else { 'WinWebDAV-Setup.exe' }
$built = Join-Path $stage $outName
if (-not (Test-Path -LiteralPath $built -PathType Leaf)) { [Console]::Error.WriteLine("ERROR: ISCC reported success but $built is missing; dist was not updated."); exit 1 }
$hash = Get-Sha256 $built
$size = (Get-Item -LiteralPath $built).Length
if (-not $TestBuild -and -not $PrereleaseSnapshot) {
    $distDir = Join-Path $root 'dist'
    if (-not (Test-Path -LiteralPath $distDir -PathType Container)) { New-Item -ItemType Directory -Path $distDir | Out-Null }
    $final = Join-Path $distDir 'WinWebDAV-Setup.exe'
    Copy-Item -LiteralPath $built -Destination $final -Force
    if ((Get-Sha256 $final) -ne $hash) { [Console]::Error.WriteLine('ERROR: copied dist installer hash mismatch.'); exit 1 }
    Write-Host "built: $final"
    Write-Host "size: $size bytes"
    Write-Host "sha256: $hash"
} elseif ($PrereleaseSnapshot) {
    Write-Host "prerelease-snapshot: $built"
    Write-Host "size: $size bytes"
    Write-Host "sha256: $hash"
    Write-Host 'NOTE: unsigned prerelease installer built from this checkout; dist frozen artifacts were not modified.'
} else {
    Write-Host "test-build: $built"
    Write-Host "size: $size bytes"
    Write-Host "sha256: $hash"
    Write-Host 'NOTE: sandbox variant is test-only and is not copied to dist.'
}
Write-Host "ISCC log: $logPath (exit $compileExit)"
exit 0
