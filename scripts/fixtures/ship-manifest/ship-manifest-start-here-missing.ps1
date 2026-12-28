Copy-Item -LiteralPath (Join-Path $root "target\release\Cofferly.exe") -Destination $packageDir
Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination $packageDir
$shippedDocs = Join-Path $packageDir "docs"
Copy-Item -LiteralPath (Join-Path $root "docs\recovery-card.md") -Destination $shippedDocs