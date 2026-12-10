param([Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+([-.][A-Za-z0-9.]+)?$')][string]$Version)
$ErrorActionPreference = 'Stop'
$workspace = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $workspace 'dist'
$output = Join-Path $workspace 'releases'
New-Item -ItemType Directory -Force -Path $output | Out-Null
Add-Type -AssemblyName System.IO.Compression

foreach ($kind in 'desktop','cli') {
    $name = "fortifast-$kind-v$Version-windows-x64.zip"
    $archivePath = Join-Path $output $name
    $files = @('fortifast-headless.exe','wintun.dll','config.example.toml','manual.example.toml','README.md')
    if ($kind -eq 'desktop') { $files += 'fortifast-desktop.exe' }
    $files += @(Get-ChildItem -LiteralPath (Join-Path $dist 'licenses'),(Join-Path $dist 'docs') -File -Recurse | ForEach-Object { [System.IO.Path]::GetRelativePath($dist,$_.FullName) })
    $stream = [System.IO.File]::Open($archivePath,[System.IO.FileMode]::Create)
    $archive = [System.IO.Compression.ZipArchive]::new($stream,[System.IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($file in ($files | Sort-Object -Unique)) {
            $source = Join-Path $dist $file
            [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,$source,$file.Replace('\','/'),[System.IO.Compression.CompressionLevel]::Optimal) | Out-Null
        }
    } finally { $archive.Dispose(); $stream.Dispose() }
    $hash = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $name" | Set-Content -LiteralPath "$archivePath.sha256" -Encoding ascii
    Write-Host "Created $archivePath"
}
