param(
    [Parameter(Mandatory)][string]$ConfigPath,
    [Parameter(Mandatory)][string]$CredentialsPath,
    [Parameter(Mandatory)][ValidateNotNullOrEmpty()][uri[]]$Targets,
    [ValidateRange(30,3600)][int]$Seconds = 60,
    [switch]$DisableFortinetFilter,
    [ValidateNotNullOrEmpty()][string]$PhysicalAdapterName = 'Ethernet',
    [switch]$KeepFilterDisabled,
    [ValidateRange(0,10)][int]$MaxRetries = 0
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$local = Join-Path $repo '.local'
New-Item -ItemType Directory -Force -Path $local | Out-Null
$stem = if ($DisableFortinetFilter) {'windows-filter-disabled'} else {'windows'}
$log = Join-Path $local ($stem + '-connect.log')
$pidFile = Join-Path $local ($stem + '-test.pid')
$resultFile = Join-Path $local ($stem + '-test-result.json')
$exe = Join-Path $repo 'dist\fortifast-headless.exe'
$exeHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
$credentials = (Resolve-Path -LiteralPath $CredentialsPath).Path
$config = (Resolve-Path -LiteralPath $ConfigPath).Path
$restoreFilter = $false
$passed = $false
$filterBefore = $null
$filterDuring = $null
$wintunBindings = @()
$trafficRoutes = @()
$wintunAddresses = @()
$activeProcess = $null
$sites = @()
$modules = @()
$stage = 'preflight'
function Get-StableNetAdapters {
    for ($attempt = 0; $attempt -lt 4; $attempt++) {
        try { return @(Get-NetAdapter -ErrorAction Stop) }
        catch {
            if ($attempt -eq 3 -or $_.Exception.Message -notmatch 'marked for deletion') { throw }
            Start-Sleep -Milliseconds 500
        }
    }
}
Push-Location -LiteralPath $repo
try {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Run this verification script elevated' }
    $baseRoutes = @(Get-NetRoute -AddressFamily IPv4 | Select-Object DestinationPrefix,InterfaceIndex,NextHop,RouteMetric)
    $baseAdapters = @(Get-StableNetAdapters | Where-Object Name -Like 'FH-*' | Select-Object -ExpandProperty ifIndex)
    $baseRules = @(Get-NetFirewallRule -Name 'FHV-IPv6-*' -PolicyStore ActiveStore -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Name)
    if ($KeepFilterDisabled -and !$DisableFortinetFilter) { throw '-KeepFilterDisabled requires -DisableFortinetFilter' }
    # Resolve outside the tunnel. These checks measure HTTPS through Wintun,
    # independently of the gateway's separately reported unresponsive DNS server.
    $httpsTargets = @()
    foreach ($url in $Targets) {
        $hostName = ([uri]$url).DnsSafeHost
        $lookup = [System.Net.Dns]::GetHostAddressesAsync($hostName)
        if (!$lookup.Wait(10000)) { throw 'Test hostname lookup timed out before any network changes' }
        $ip = $lookup.Result | Where-Object AddressFamily -EQ InterNetwork | Select-Object -First 1
        if (!$ip) { throw 'Test hostname has no IPv4 address' }
        $httpsTargets += @{url=$url;host=$hostName;ip=$ip.IPAddressToString}
    }
    if ($DisableFortinetFilter) {
        $stage = 'disable-ethernet-filter'
        $existingClients = @(Get-Process -Name fortifast-headless,ipsec,FortiClient -ErrorAction SilentlyContinue)
        if ($existingClients.Count) { throw 'Close active Fortinet/headless client processes before changing the physical adapter binding' }
        $filterBefore = & (Join-Path $PSScriptRoot 'set-fortinet-filter.ps1') -AdapterName $PhysicalAdapterName -State Status
        $restoreFilter = $filterBefore.Installed -and $filterBefore.Enabled
        & (Join-Path $PSScriptRoot 'set-fortinet-filter.ps1') -AdapterName $PhysicalAdapterName -State Disabled | Out-Null
        $linkDeadline = (Get-Date).AddSeconds(30)
        while ((Get-NetAdapter -Name $PhysicalAdapterName).Status -ne 'Up' -and (Get-Date) -lt $linkDeadline) { Start-Sleep -Milliseconds 500 }
        if ((Get-NetAdapter -Name $PhysicalAdapterName).Status -ne 'Up') { throw 'Physical adapter did not reconnect after unbinding the filter' }
        $filterDuring = & (Join-Path $PSScriptRoot 'set-fortinet-filter.ps1') -AdapterName $PhysicalAdapterName -State Status
        if ($filterDuring.Enabled) { throw 'FortiClient filter must be disabled for this test' }
    }
    $stage = 'start-client'
    $arguments = @('connect',"`"$config`"",'--credentials',"`"$credentials`"",'--seconds',[string]$Seconds,'--max-retries',[string]$MaxRetries,'--verbose','--color','never')
    $process = Start-Process -FilePath $exe -ArgumentList $arguments -WorkingDirectory $repo -WindowStyle Hidden -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $local ($stem + '-connect.out'))
    $activeProcess = $process
    $process.Handle | Out-Null
    $process.Id | Set-Content -LiteralPath $pidFile
    $deadline = (Get-Date).AddSeconds(55)
    while ((Get-Date) -lt $deadline -and !$process.HasExited) {
        if ((Test-Path -LiteralPath $log) -and (Get-Content -LiteralPath $log -Raw) -match 'VPN connected') { break }
        Start-Sleep -Milliseconds 500
    }
    $connected = (Test-Path -LiteralPath $log) -and (Get-Content -LiteralPath $log -Raw) -match 'VPN connected'
    if ($connected) {
        $stage = 'capture-active-adapter-and-modules'
        $modules = @($process.Modules | Select-Object -ExpandProperty ModuleName)
        $testAdapters = @(Get-StableNetAdapters | Where-Object {$_.Name -like 'FH-*' -and $_.ifIndex -notin $baseAdapters})
        foreach ($adapter in $testAdapters) {
            $wintunAddresses += @(Get-NetIPAddress -InterfaceIndex $adapter.ifIndex -AddressFamily IPv4 | Select-Object InterfaceIndex,AddressState,SkipAsSource)
            $allBindings = @(Get-NetAdapterBinding -Name $adapter.Name -AllBindings -ErrorAction Stop)
            $fortiBindings = @($allBindings | Where-Object ComponentID -EQ 'ft_fortifilter')
            $wintunBindings += [pscustomobject]@{Name=$adapter.Name;ComponentID='ft_fortifilter';Installed=($fortiBindings.Count -gt 0);Enabled=(@($fortiBindings | Where-Object Enabled).Count -gt 0);bindings_inspected=$allBindings.Count}
        }
        $stage = 'https-through-wintun'
        foreach ($target in $httpsTargets) {
            $url = $target.url
            try {
                $hostName = $target.host
                $route = $null
                for ($attempt=0; $attempt -lt 5; $attempt++) {
                    try { $route = Find-NetRoute -RemoteIPAddress $target.ip -ErrorAction Stop | Where-Object {$_.PSObject.Properties.Name -contains 'DestinationPrefix'} | Select-Object -First 1; break }
                    catch { if ($attempt -eq 4) {throw}; Start-Sleep -Milliseconds 500 }
                }
                $usesWintun = $route.InterfaceIndex -in @($testAdapters | Select-Object -ExpandProperty ifIndex)
                $trafficRoutes += @{host=$hostName;through_wintun=$usesWintun}
                if (!$usesWintun) { throw 'Test request would bypass the Wintun interface' }
                $curlError = Join-Path $local ($stem + '-' + $hostName + '-curl.log')
                $response = & curl.exe --silent --show-error --location --max-time 12 --noproxy '*' --resolve ($hostName + ':443:' + $target.ip) --output NUL --write-out '%{http_code}' $url 2>$curlError
                if ($LASTEXITCODE -ne 0) { throw ('HTTPS request failed: ' + (Get-Content -LiteralPath $curlError -Raw)) }
                $sites += @{url=$url;status=[int]$response;error=$null;dns_resolved_before_vpn=$true;tls_certificate_validation=$true}
            } catch {
                $status = if ($_.Exception.Response) { [int]$_.Exception.Response.StatusCode } else { $null }
                $sites += @{url=$url;status=$status;error=$_.Exception.Message}
            }
        }
    } else { $modules = @() }
    $stage = 'wait-for-normal-disconnect'
    # The bounded client exits itself, exercising the normal network restoration path.
    while (!$process.HasExited) { Start-Sleep -Milliseconds 500; $process.Refresh() }
    $process.WaitForExit()
    $exitCode = $process.ExitCode
    $stage = 'check-cleanup'
    $remainingAdapters = @(Get-StableNetAdapters | Where-Object {$_.Name -like 'FH-*' -and $_.ifIndex -notin $baseAdapters} | Select-Object -ExpandProperty ifIndex)
    $remainingRules = @(Get-NetFirewallRule -Name 'FHV-IPv6-*' -PolicyStore ActiveStore -ErrorAction SilentlyContinue | Where-Object Name -NotIn $baseRules | Select-Object -ExpandProperty Name)
    $afterRoutes = @(Get-NetRoute -AddressFamily IPv4 | Select-Object DestinationPrefix,InterfaceIndex,NextHop,RouteMetric)
    $routeChanges = @(Compare-Object $baseRoutes $afterRoutes -Property DestinationPrefix,InterfaceIndex,NextHop,RouteMetric)
    $fortinetModules = @($modules | Where-Object {$_ -ne 'fortifast-headless.exe' -and $_ -match 'Forti|^libcfg|^FCCrypt|^utilsdll'})
    if ($DisableFortinetFilter) { $filterDuring = & (Join-Path $PSScriptRoot 'set-fortinet-filter.ps1') -AdapterName $PhysicalAdapterName -State Status }
    $passed = $connected -and $exitCode -eq 0 -and $sites.Count -eq $Targets.Count -and !@($sites | Where-Object status -NE 200).Count -and !@($trafficRoutes | Where-Object through_wintun -NE $true).Count -and !$remainingAdapters.Count -and !$remainingRules.Count -and !$routeChanges.Count -and !$fortinetModules.Count -and !@($wintunBindings | Where-Object Enabled).Count -and (!$DisableFortinetFilter -or !$filterDuring.Enabled)
    if ($passed -and $KeepFilterDisabled) { $restoreFilter = $false }
    @{passed=$passed;connected=$connected;exit_code=$exitCode;executable_sha256=$exeHash;sites=$sites;traffic_routes=$trafficRoutes;fortinet_modules=$fortinetModules;remaining_adapters=$remainingAdapters;remaining_firewall_rules=$remainingRules;route_changes=$routeChanges;physical_filter_before=$filterBefore;physical_filter_during=$filterDuring;wintun_filter_bindings=$wintunBindings;wintun_addresses=$wintunAddresses;kept_filter_disabled=($passed -and [bool]$KeepFilterDisabled)} |
        ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $resultFile
} catch {
    @{verification_error=$_.Exception.Message;stage=$stage;script_stack=$_.ScriptStackTrace;sites=$sites;physical_filter_before=$filterBefore;physical_filter_during=$filterDuring;wintun_filter_bindings=$wintunBindings;traffic_routes=$trafficRoutes} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $resultFile
    throw
} finally {
    # The bounded client must finish its own route/adapter cleanup before rollback.
    if ($activeProcess -and !$activeProcess.HasExited) { $activeProcess.WaitForExit() }
    if ($restoreFilter) { & (Join-Path $PSScriptRoot 'set-fortinet-filter.ps1') -AdapterName $PhysicalAdapterName -State Enabled | Out-Null }
    Pop-Location
}
