Copy-Item -LiteralPath (Join-Path $root "target\release\Cofferly.exe") -Destination $packageDir
Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination $packageDir
@"
On first run, Cofferly generates a six-object Coffer Story. Write it down and store it safely.
"@ | Set-Content -LiteralPath (Join-Path $packageDir "START-HERE.txt")