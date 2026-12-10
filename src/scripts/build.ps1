param([switch]$SkipChecks)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $repo
try {
    if (!$SkipChecks) {
        cargo fmt --all --check
        if ($LASTEXITCODE) { throw 'Formatting failed' }
        cargo clippy --workspace --all-targets -- -D warnings
        if ($LASTEXITCODE) { throw 'Clippy failed' }
        cargo test --workspace
        if ($LASTEXITCODE) { throw 'Tests failed' }
    }
    cargo build --workspace --release
    if ($LASTEXITCODE) { throw 'Release build failed' }
    $archive = Join-Path $repo '.tools\wintun.zip'
    $unpacked = Join-Path $repo '.tools\wintun'
    $dll = Join-Path $unpacked 'wintun\bin\amd64\wintun.dll'
    if (!(Test-Path -LiteralPath $dll)) {
        New-Item -ItemType Directory -Force -Path (Join-Path $repo '.tools') | Out-Null
        Invoke-WebRequest -Uri 'https://www.wintun.net/builds/wintun-0.14.1.zip' -OutFile $archive
        Expand-Archive -LiteralPath $archive -DestinationPath $unpacked -Force
    }
    $expected = 'E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE'
    if ((Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash -ne $expected) { throw 'Wintun checksum mismatch' }
    $dist = Join-Path $repo 'dist'
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    Copy-Item -LiteralPath 'target\release\fortifast-headless.exe','target\release\fortifast-desktop.exe' -Destination $dist
    Copy-Item -LiteralPath $dll -Destination $dist
    & (Join-Path $PSScriptRoot 'write-licenses.ps1') -Destination (Join-Path $dist 'licenses')
    foreach ($name in 'Fantasque-OFL.txt','Rajdhani-OFL.txt','Inter-OFL.txt','WINTUN-LICENSE.txt') {
        $oldLicense = Join-Path $dist $name
        if (Test-Path -LiteralPath $oldLicense) { Remove-Item -LiteralPath $oldLicense }
    }
    Copy-Item -LiteralPath 'config.example.toml','manual.example.toml' -Destination $dist
    $images = Join-Path $dist 'docs\images'
    New-Item -ItemType Directory -Force -Path $images | Out-Null
    Copy-Item -LiteralPath 'docs\images\logo.png','docs\images\dashboard.png','docs\images\profiles.png','docs\images\logs.png' -Destination $images
    $readme = (Get-Content -LiteralPath (Join-Path $repo '..\README.md') -Raw).Replace('src/docs/images/','docs/images/').Replace('(LICENSE)','(licenses/LICENSE.txt)')
    $readme | Set-Content -LiteralPath (Join-Path $dist 'README.md') -NoNewline
    Get-FileHash -LiteralPath (Join-Path $dist 'fortifast-headless.exe'),(Join-Path $dist 'fortifast-desktop.exe') -Algorithm SHA256 | ForEach-Object { '{0}  {1}' -f $_.Hash.ToLowerInvariant(), (Split-Path -Leaf $_.Path) } | Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS')
    Write-Host "Built FortiFast CLI and desktop in $dist"
} finally { Pop-Location }

