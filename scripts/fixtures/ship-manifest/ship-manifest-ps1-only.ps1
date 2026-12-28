Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination $packageDir
Copy-Item -LiteralPath (Join-Path $root "SECURITY.md") -Destination $packageDir
@"
On first run Cofferly shows the Coffer Rotunda layout and a printed Recovery Code.
"@ | Set-Content -LiteralPath (Join-Path $packageDir "START-HERE.txt")
