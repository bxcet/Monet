<# Development tool: builds and restarts Monet in preview mode with throw-away data. #>
param([string]$DataDir = "$env:TEMP\monet-dev", [string]$Target = "$PSScriptRoot\..\target", [string]$BuildProfile = 'fast', [switch]$NoBuild)
$env:CARGO_TARGET_DIR = $Target; $env:MONET_HOME = $DataDir
$exe = "$Target\$BuildProfile\monet.exe"
if (Get-Process monet -ErrorAction SilentlyContinue) {
  & (Get-Process monet | Select-Object -First 1).Path --quit
  Get-Process monet -ErrorAction SilentlyContinue | Wait-Process -Timeout 5 -ErrorAction SilentlyContinue
}
if (-not $NoBuild) { cargo build --profile $BuildProfile -p monet-shell -p monet-recovery 2>&1 | Select-String '^(error|warning: unused)|-->|Finished' }
if ($NoBuild -or $LASTEXITCODE -eq 0) { Start-Process $exe }
