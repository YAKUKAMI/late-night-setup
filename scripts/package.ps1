# Builds dist\Late-Night-Setup-<version>-win-x64.zip: Electron with the app inside, ready to unzip and run.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = (Get-Content "$root\package.json" -Raw | ConvertFrom-Json).version
$dist = "$root\dist"
$out = "$dist\Late Night Setup"
$zip = "$dist\Late-Night-Setup-$version-win-x64.zip"

if (Test-Path $dist) { Remove-Item $dist -Recurse -Force }
$null = New-Item -ItemType Directory $out
Copy-Item "$root\node_modules\electron\dist\*" $out -Recurse
Rename-Item "$out\electron.exe" 'Late Night Setup.exe'
Rename-Item "$out\LICENSE" 'LICENSE.electron.txt'
Remove-Item "$out\resources\default_app.asar"
$app = New-Item -ItemType Directory "$out\resources\app"
Copy-Item "$root\src", "$root\package.json", "$root\README.md", "$root\LICENSE" $app -Recurse

& "$env:SystemRoot\System32\tar.exe" -a -c -f $zip -C $dist 'Late Night Setup'
if ($LASTEXITCODE -ne 0) { throw 'Creating the zip failed' }
"$zip"
"SHA256 $((Get-FileHash $zip -Algorithm SHA256).Hash)"
