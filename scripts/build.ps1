<#
.SYNOPSIS
  Gimbo Start build script.

.DESCRIPTION
  Builds the release and packs dist\GimboStart-<version>\ (exe and licence, nothing else)
  into dist\Gimbo-Start-v<version>-Portable-win-x64.zip. With Inno Setup 6 installed it also builds
  dist\Gimbo-Start-Setup-v<version>.exe (-Setup makes that a must).
  The ZIP is packed with 7-Zip when it is there (smaller), otherwise with Compress-Archive.
  No administrator rights needed.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\build.ps1 -Test
#>
param(
    [switch]$Test,
    [switch]$Setup,
    [switch]$NoPackage
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Error 'cargo not found. Install Rust as described in README.md > "Build".'
}
& cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
if ($Test) {
    & cargo test --release
    if ($LASTEXITCODE -ne 0) { throw "tests failed ($LASTEXITCODE)" }
}

$exe = Join-Path $root 'target\release\GimboStart.exe'
if (-not (Test-Path $exe)) { throw "no output: $exe" }
$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Write-Host "Built: $exe ($version, $([math]::Round((Get-Item $exe).Length / 1KB)) KB)"
if ($NoPackage) { return }

$dist = Join-Path $root "dist\GimboStart-$version"
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force -Path $dist | Out-Null
Copy-Item $exe $dist
# one licence file: ours and those of the crates in the exe
(Get-Content -Raw -Encoding UTF8 (Join-Path $root 'LICENSE')) + "`r`n" + (Get-Content -Raw -Encoding UTF8 (Join-Path $root 'THIRD-PARTY-NOTICES.txt')) | Set-Content -Encoding utf8 (Join-Path $dist 'LICENSE.txt')

# the name the update check looks for: "-v<version>" and "Portable"
$zip = Join-Path $root "dist\Gimbo-Start-v$version-Portable-win-x64.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
$7z = @((Get-Command 7z -ErrorAction SilentlyContinue).Source, "$env:ProgramFiles\7-Zip\7z.exe") | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if ($7z) {
    # plain Deflate at the strongest setting: every unzip tool (and the app's own updater) reads it
    & $7z a -tzip -mx=9 -mfb=258 -mpass=15 -bso0 -bsp0 $zip (Join-Path $dist '*')
    if ($LASTEXITCODE -ne 0) { throw "7-Zip failed ($LASTEXITCODE)" }
} else {
    Compress-Archive -Path (Join-Path $dist '*') -DestinationPath $zip -CompressionLevel Optimal
}
Write-Host "Package: $zip ($([math]::Round((Get-Item $zip).Length / 1MB, 1)) MB)"

$iscc = @((Get-Command iscc -ErrorAction SilentlyContinue).Source,
          "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
          "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) {
    if ($Setup) { throw 'Inno Setup 6 (ISCC.exe) not found' }
    Write-Host 'No setup: Inno Setup 6 is not installed (the ZIP is complete).'
    return
}
& $iscc /Q "/DAppVersion=$version" "/DSourceDir=$dist" (Join-Path $root 'installer\GimboStart.iss')
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed ($LASTEXITCODE)" }
$setupExe = Join-Path $root "dist\Gimbo-Start-Setup-v$version.exe"
if (-not (Test-Path $setupExe)) { throw "no setup: $setupExe" }
Write-Host "Setup: $setupExe ($([math]::Round((Get-Item $setupExe).Length / 1MB, 1)) MB)"
