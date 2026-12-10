param([Parameter(Mandatory=$true)][string]$TestExecutable)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$local = Join-Path $repo '.local'
New-Item -ItemType Directory -Force -Path $local | Out-Null
$env:FORTIFAST_LIVE_ROOT = $repo
$env:FORTIFAST_VISUAL_OUTPUT = Join-Path $repo 'analysis\desktop-screens'
$test = (Resolve-Path -LiteralPath $TestExecutable).Path
$log = Join-Path $local 'desktop-live.log'
try {
    $errorLog = Join-Path $local 'desktop-live-error.log'
    $process = Start-Process -FilePath $test -ArgumentList @('live_desktop_connection','--ignored','--nocapture') -WorkingDirectory $repo -WindowStyle Hidden -PassThru -Wait -RedirectStandardOutput $log -RedirectStandardError $errorLog
    $code = $process.ExitCode
    @{passed=($code -eq 0);exit_code=$code;finished_at=(Get-Date).ToString('o');test_executable_sha256=(Get-FileHash -LiteralPath $test -Algorithm SHA256).Hash} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $local 'desktop-live-result.json')
    exit $code
} catch {
    @{passed=$false;error=$_.Exception.Message} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $local 'desktop-live-result.json')
    exit 1
}
