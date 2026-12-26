#requires -Version 7.0
param([string]$CargoConfig)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $root
try {
    $cargoOptions = @()
    if ($CargoConfig) { $cargoOptions = @('--config', $CargoConfig) }
    cargo @cargoOptions build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
    $metadata = cargo @cargoOptions metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Could not read dependency metadata' }
    $project = $metadata | ConvertFrom-Json -AsHashtable
    $exe = Join-Path $project.target_directory 'release/gittools.exe'
    $staging = Join-Path $project.target_directory ('packages/package-' + [guid]::NewGuid().ToString('N'))
    $licenses = Join-Path $staging 'licenses'
    New-Item -ItemType Directory -Path $licenses | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $staging 'GitTools.exe')
    foreach ($path in 'README.md', 'LICENSE', 'assets/gittools.png', 'docs/usage.md', 'docs/screenshots') {
        $destination = Join-Path $staging $path
        [void][System.IO.Directory]::CreateDirectory((Split-Path -Parent $destination))
        Copy-Item -LiteralPath $path -Destination $destination -Recurse
    }
    $index = foreach ($package in ($project.packages | Sort-Object name,version)) {
        if (-not $package.source) { continue }
        $folder = Split-Path -Parent $package.manifest_path
        $key = $package.name + '-' + $package.version
        $notices = @(Get-ChildItem -LiteralPath $folder -File | Where-Object Name -Match '^(license|licence|copying|notice|copyright)')
        if ($notices.Count -eq 0 -and $package.license -like '*Apache-2.0*') {
            $cpui = $project.packages | Where-Object name -EQ 'cpui' | Select-Object -First 1
            $notices = @(Get-Item -LiteralPath (Join-Path (Split-Path -Parent $cpui.manifest_path) 'LICENSE'))
        }
        foreach ($notice in $notices) {
            Copy-Item -LiteralPath $notice.FullName -Destination (Join-Path $licenses ($key + '-' + $notice.Name + '.txt'))
        }
        "$key    $($package.license)    $($package.repository)"
    }
    $index | Set-Content -LiteralPath (Join-Path $licenses 'dependencies.txt') -Encoding utf8
    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $archive = Join-Path $dist 'GitTools-Windows-x64.zip'
    Compress-Archive -Path (Join-Path $staging '*') -DestinationPath $archive -Force
    Copy-Item -LiteralPath $exe -Destination (Join-Path $root 'GitTools.exe') -Force
    Get-Item -LiteralPath $archive | Select-Object FullName,Length
} finally {
    Pop-Location
}
