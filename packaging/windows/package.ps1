$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot '../..'
$output = Join-Path $root 'dist/windows'
$binary = Join-Path $output 'liteauth.exe'

New-Item -ItemType Directory -Force -Path $output | Out-Null
Copy-Item -LiteralPath (Join-Path $root 'target/release/liteauth.exe') -Destination $binary
Compress-Archive -LiteralPath $binary -DestinationPath (Join-Path $output 'liteauth-windows-x64.zip') -Force
