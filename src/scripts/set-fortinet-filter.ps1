param(
    [ValidateNotNullOrEmpty()][string]$AdapterName = 'Ethernet',
    [ValidateSet('Status','Enabled','Disabled')][string]$State = 'Status'
)
$ErrorActionPreference = 'Stop'
$adapters = @(Get-NetAdapter -IncludeHidden | Where-Object Name -EQ $AdapterName)
if ($adapters.Count -ne 1) { throw 'Specify the exact name of one existing network adapter' }
$binding = @(Get-NetAdapterBinding -Name $adapters[0].Name -ComponentID 'ft_fortifilter' -ErrorAction SilentlyContinue)
if (!$binding.Count) {
    if ($State -eq 'Enabled') { throw 'The FortiClient packet filter is not installed on this adapter' }
    [pscustomobject]@{Adapter=$AdapterName;ComponentID='ft_fortifilter';Installed=$false;Enabled=$false}
    return
}
if ($binding.Count -ne 1) { throw 'Binding selection was ambiguous; no changes made' }
if ($State -ne 'Status') {
    $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Run PowerShell as administrator to change adapter bindings' }
    $desired = $State -eq 'Enabled'
    if ($binding[0].Enabled -ne $desired) {
        if ($desired) { Enable-NetAdapterBinding -Name $adapters[0].Name -ComponentID 'ft_fortifilter' -Confirm:$false | Out-Null }
        else { Disable-NetAdapterBinding -Name $adapters[0].Name -ComponentID 'ft_fortifilter' -Confirm:$false | Out-Null }
    }
    $binding = @(Get-NetAdapterBinding -Name $adapters[0].Name -ComponentID 'ft_fortifilter')
    if ($binding[0].Enabled -ne $desired) { throw 'Windows did not apply the requested binding state' }
}
[pscustomobject]@{Adapter=$AdapterName;ComponentID='ft_fortifilter';Installed=$true;Enabled=[bool]$binding[0].Enabled}
