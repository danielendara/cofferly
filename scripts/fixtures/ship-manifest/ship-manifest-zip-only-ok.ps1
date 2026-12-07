Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination $packageDir
Set-Content -LiteralPath (Join-Path $packageDir "START-HERE.txt")