# Builds dist\Late-Night-Setup-<version>-win-x64.zip, ready to unzip and run.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$dist = "$root\dist"
$out = "$dist\Late Night Setup"

# Rust writes source paths into the program, and those contain the name of whoever builds it.
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~"
cargo build --release --locked --manifest-path "$root\Cargo.toml"
if ($LASTEXITCODE -ne 0) { throw 'The build failed' }
$metadata = cargo metadata --format-version 1 --locked --manifest-path "$root\Cargo.toml" | ConvertFrom-Json
$app = $metadata.packages | Where-Object { $_.name -eq 'late-night-setup' }
$zip = "$dist\Late-Night-Setup-$($app.version)-win-x64.zip"

$program = "$($metadata.target_directory)\release\late-night-setup.exe"
if ([IO.File]::ReadAllText($program, [Text.Encoding]::GetEncoding(28591)).Contains($env:USERPROFILE)) { throw 'The program contains the path of your user folder' }

if (Test-Path $dist) { Remove-Item $dist -Recurse -Force }
$null = New-Item -ItemType Directory $out
Copy-Item $program "$out\Late Night Setup.exe"
Copy-Item "$root\README.md", "$root\LICENSE" $out

# The libraries' licenses ask to be passed on with the program.
$used = cargo tree --edges normal --prefix none --format '{p}' --locked --manifest-path "$root\Cargo.toml" | ForEach-Object { ($_ -split ' ')[0] }
$licenses = foreach ($package in $metadata.packages | Where-Object { $_.name -in $used -and $_.name -ne $app.name } | Sort-Object name) {
    $file = Get-ChildItem (Split-Path $package.manifest_path) -File | Where-Object { $_.Name -match '^license.*mit' } | Select-Object -First 1
    "==== $($package.name) $($package.version) ($($package.license)) $($package.repository)`r`n"
    if ($file) { Get-Content $file.FullName -Raw } else { throw "No license file for $($package.name)" }
}
$licenses -join "`r`n" | Set-Content "$out\LICENSES-libraries.txt" -Encoding utf8

& "$env:SystemRoot\System32\tar.exe" -a -c -f $zip -C $dist 'Late Night Setup'
if ($LASTEXITCODE -ne 0) { throw 'Creating the zip failed' }
"$zip"
"SHA256 $((Get-FileHash $zip -Algorithm SHA256).Hash)"
