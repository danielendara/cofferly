Copy-Item -LiteralPath (Join-Path $root "target\release\Cofferly.exe") -Destination $packageDir
Copy-Item -LiteralPath (Join-Path $root "SECURITY.md") -Destination $packageDir
$shippedStoryLicense = Join-Path $packageDir "assets\story-icons"
Copy-Item -LiteralPath (Join-Path $root "assets\story-icons\LICENSE.txt") -Destination $shippedStoryLicense
@"
On first run Cofferly shows the Coffer Rotunda layout and a printed Recovery Code.
"@ | Set-Content -LiteralPath (Join-Path $packageDir "START-HERE.txt")