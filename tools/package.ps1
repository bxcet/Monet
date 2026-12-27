<#
Development tool: builds the release and makes one file for installing, `target\Monet-Setup.exe`.
It is monet.exe with a ZIP file at its end that holds the recovery program and the licences.
  package.ps1 [-NoBuild]
#>
param([switch]$NoBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (!$NoBuild) { cargo build --release --workspace --locked --manifest-path "$root\Cargo.toml"; if ($LASTEXITCODE) { exit 1 } }
$release = if ($env:CARGO_TARGET_DIR) { "$env:CARGO_TARGET_DIR\release" } else { "$root\target\release" }
$files = "$release\monet-recovery.exe", "$root\assets\fonts\GoogleSansFlex-OFL.txt", "$root\assets\fonts\MaterialSymbols-LICENSE.txt", "$root\assets\models\U2Net-LICENSE.txt", "$root\docs\third-party-licenses.md"
$zip = "$release\payload.zip"
Compress-Archive -Path $files -DestinationPath $zip -Force
$out = "$(Split-Path $release)\Monet-Setup.exe"
[IO.File]::WriteAllBytes($out, [IO.File]::ReadAllBytes("$release\monet.exe") + [IO.File]::ReadAllBytes($zip))
Remove-Item $zip
"$out, {0:n1} MB" -f ((Get-Item $out).Length / 1MB)
