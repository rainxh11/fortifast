param([Parameter(Mandatory)][string]$Destination)
$ErrorActionPreference = 'Stop'
$workspace = Split-Path -Parent $PSScriptRoot
$root = Split-Path -Parent $workspace
New-Item -ItemType Directory -Force -Path $Destination | Out-Null
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $Destination 'LICENSE.txt')
Copy-Item -LiteralPath (Join-Path $workspace 'crates\fortifast-desktop\assets\Rajdhani-OFL.txt'),(Join-Path $workspace 'crates\fortifast-desktop\assets\Fantasque-OFL.txt') -Destination $Destination
Copy-Item -LiteralPath (Join-Path $workspace '.tools\wintun\wintun\LICENSE.txt') -Destination (Join-Path $Destination 'WINTUN-LICENSE.txt')
Copy-Item -LiteralPath (Join-Path $workspace 'vendor\gpui-pre-windows\LICENSE-APACHE') -Destination (Join-Path $Destination 'GPUI-WINDOWS-APACHE.txt')

$metadata = cargo metadata --locked --filter-platform x86_64-pc-windows-msvc --manifest-path (Join-Path $workspace 'Cargo.toml') --format-version 1 | ConvertFrom-Json -Depth 100
if ($LASTEXITCODE) { throw 'Cannot read dependency license metadata' }
$notices = [System.Text.StringBuilder]::new()
[void]$notices.AppendLine('FortiFast Rust dependency notices')
[void]$notices.AppendLine('Windows workspace dependency inventory, including build and test dependencies.')
foreach ($package in ($metadata.packages | Sort-Object name,version)) {
    [void]$notices.AppendLine("`n============================================================")
    [void]$notices.AppendLine(($package.name + ' ' + $package.version))
    [void]$notices.AppendLine(('SPDX license expression: ' + $package.license))
    [void]$notices.AppendLine(('Authors: ' + ($package.authors -join ', ')))
    [void]$notices.AppendLine(('Source: ' + $package.repository))
    $directory = Split-Path -Parent $package.manifest_path
    $files = @(Get-ChildItem -LiteralPath $directory -File -Recurse | Where-Object Name -Match '^(LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE)([.\-_]|$)')
    if ($package.license_file) {
        $files += Get-Item -LiteralPath (Join-Path $directory $package.license_file)
    }
    if (!$files.Count -and !$package.source) {
        $files = @(Get-Item -LiteralPath (Join-Path $root 'LICENSE'))
    }
    if (!$files.Count) {
        $cache = Join-Path $workspace ('licenses\rust\' + $package.name + '-' + $package.version)
        $files = @(Get-ChildItem -LiteralPath $cache -File -ErrorAction SilentlyContinue)
    }
    foreach ($file in ($files | Sort-Object FullName -Unique)) {
        [void]$notices.AppendLine(("`n--- " + $file.Name + " ---`n"))
        [void]$notices.AppendLine((Get-Content -LiteralPath $file.FullName -Raw))
    }
    if (!$files.Count) { throw ('License text missing for ' + $package.name + ' ' + $package.version) }
}
$notices.ToString() | Set-Content -LiteralPath (Join-Path $Destination 'RUST-DEPENDENCIES.txt') -Encoding utf8
