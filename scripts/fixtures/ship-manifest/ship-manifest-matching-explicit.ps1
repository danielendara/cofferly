Copy-Item -LiteralPath (Join-Path $root "target\release\Cofferly.exe") -Destination $packageDir
Copy-Item -LiteralPath (Join-Path $root "SECURITY.md") -Destination $packageDir
$shippedStoryLicense = Join-Path $packageDir "assets\story-icons"
Copy-Item -LiteralPath (Join-Path $root "assets\story-icons\LICENSE.txt") -Destination $shippedStoryLicense