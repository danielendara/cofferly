param(
    [string]$Version = "",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($Version)) {
    $cargoToml = Join-Path $PSScriptRoot "..\Cargo.toml"
    $Version = (Select-String -Path $cargoToml -Pattern '^version\s*=\s*"([^"]+)"').Matches.Groups[1].Value
}
if ([string]::IsNullOrWhiteSpace($Version)) { throw "Could not resolve version from Cargo.toml" }
$PackageVersion = $Version -replace '^v', ''
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$dist = Join-Path $root "dist"
$packageName = "Cofferly-$PackageVersion-windows-x64"
$packageDir = Join-Path $dist $packageName
$zipPath = Join-Path $dist "$packageName.zip"
$cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"

if (-not (Test-Path $cargo)) {
    $cargo = "cargo"
}

Push-Location $root
try {
    if (-not $SkipBuild) {
        & $cargo build --release --locked
    }

    if (Test-Path $packageDir) {
        Remove-Item -LiteralPath $packageDir -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $packageDir | Out-Null

    Copy-Item -LiteralPath (Join-Path $root "target\release\Cofferly.exe") -Destination $packageDir
    Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination $packageDir
    Copy-Item -LiteralPath (Join-Path $root "LICENSE") -Destination $packageDir
    Copy-Item -LiteralPath (Join-Path $root "CHANGELOG.md") -Destination $packageDir
    Copy-Item -LiteralPath (Join-Path $root "SECURITY.md") -Destination $packageDir

    $shippedDocs = Join-Path $packageDir "docs"
    New-Item -ItemType Directory -Force -Path $shippedDocs | Out-Null
    Copy-Item -LiteralPath (Join-Path $root "docs\recovery-card.md") -Destination $shippedDocs

    $shippedStoryLicense = Join-Path $packageDir "assets\story-icons"
    New-Item -ItemType Directory -Force -Path $shippedStoryLicense | Out-Null
    Copy-Item -LiteralPath (Join-Path $root "assets\story-icons\LICENSE.txt") -Destination $shippedStoryLicense

    @"
Cofferly $PackageVersion

Run Cofferly.exe to start.
On a first run Cofferly shows you a layout: four objects, each standing on its own pedestal. Remember which object goes where; the order does not matter.
You also get a printed Recovery Code. Print it or use docs\recovery-card.md, and store it away from the computer.

Data is stored locally in the Windows app data folder.
"@ | Set-Content -LiteralPath (Join-Path $packageDir "START-HERE.txt")

    if (Test-Path $zipPath) {
        Remove-Item -LiteralPath $zipPath -Force
    }
    Compress-Archive -Path (Join-Path $packageDir "*") -DestinationPath $zipPath

    Write-Host "Created $zipPath"
}
finally {
    Pop-Location
}
