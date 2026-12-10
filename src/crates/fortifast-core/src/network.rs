//! Windows networking adapter. Wintun is the only external runtime component.
#[cfg(windows)]
mod windows {
    use crate::{crypto, ike::ModeConfig};
    use anyhow::{Context, Result, ensure};
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        net::Ipv4Addr,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        sync::Arc,
    };

    pub fn powershell(script: &str) -> Result<String> {
        use std::os::windows::process::CommandExt;
        let result = Command::new("powershell.exe")
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                script,
            ])
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .output()
            .context("Cannot start Windows network configuration helper")?;
        ensure!(
            result.status.success(),
            "Windows networking command failed (exit {}): {}{}",
            result.status,
            String::from_utf8_lossy(&result.stderr).trim(),
            String::from_utf8_lossy(&result.stdout).trim()
        );
        Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
    }
    pub fn require_admin() -> Result<()> {
        let value = powershell(
            "$p=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent()); if ($p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {'yes'} else {'no'}",
        )?;
        ensure!(
            value == "yes",
            "Connect requires an elevated terminal (Run as administrator) to create Wintun and configure routes. 'inspect' and 'probe --data' work without elevation"
        );
        Ok(())
    }
    pub fn default_dll() -> Result<PathBuf> {
        Ok(std::env::current_exe()?
            .parent()
            .context("Missing executable directory")?
            .join("wintun.dll"))
    }
    pub fn verify_dll(path: &Path) -> Result<PathBuf> {
        let path = path
            .canonicalize()
            .context("wintun.dll is missing: run scripts/build.ps1")?;
        let data = fs::read(&path)?;
        ensure!(
            hex::encode(Sha256::digest(&data))
                == "e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce",
            "Expected the official Wintun 0.14.1 amd64 DLL; checksum mismatch"
        );
        Ok(path)
    }

    pub struct Adapter {
        pub session: Arc<wintun::Session>,
        adapter: Arc<wintun::Adapter>,
        name: String,
        firewall: String,
        pub index: u32,
        bypass: Option<(Ipv4Addr, u32, Ipv4Addr)>,
    }
    impl Adapter {
        pub fn create(dll: &Path, gateway: Ipv4Addr) -> Result<Self> {
            let dll = verify_dll(dll)?;
            // SAFETY: only the pinned official Wintun DLL at this absolute path is loaded.
            // The safe wrapper owns its handles and all packet ring-buffer lifetimes.
            let library = unsafe { wintun::load_from_path(&dll) }?;
            let suffix = hex::encode(crypto::random::<4>()?);
            let name = format!("FH-{suffix}");
            let adapter = wintun::Adapter::create(&library, &name, "FortinetHeadless", None)
                .context("Cannot create Wintun adapter")?;
            let index = adapter.get_adapter_index()?;
            // Windows may automatically bind installed third-party filters to new
            // adapters. Our IPsec data path must not inherit FortiClient's filter.
            // This is a no-op when FortiClient is absent and changes only our new adapter.
            powershell(&format!(
                "$ErrorActionPreference='Stop'; $binding=Get-NetAdapterBinding -Name '{name}' -AllBindings | Where-Object ComponentID -EQ 'ft_fortifilter'; if ($binding -and $binding.Enabled) {{Disable-NetAdapterBinding -Name '{name}' -ComponentID 'ft_fortifilter' -Confirm:$false | Out-Null}}; $binding=Get-NetAdapterBinding -Name '{name}' -AllBindings | Where-Object ComponentID -EQ 'ft_fortifilter'; if ($binding -and $binding.Enabled) {{throw 'FortiClient filter remained bound to the new Wintun interface'}}; exit 0"
            ))?;
            let session = Arc::new(adapter.start_session(0x40_0000)?);
            let mut out = Self {
                session,
                adapter,
                name: name.clone(),
                firewall: format!("FHV-IPv6-{suffix}"),
                index,
                bypass: None,
            };
            // Keep the VPN transport on its original physical route, before adding VPN routes.
            let route = powershell(&format!(
                "$ErrorActionPreference='Stop'; $r=Find-NetRoute -RemoteIPAddress '{gateway}' | Where-Object {{$_.PSObject.Properties.Name -contains 'DestinationPrefix'}} | Select-Object -First 1; if (!$r) {{throw 'No gateway route found'}}; [string]$r.InterfaceIndex + ',' + [string]$r.NextHop + ',' + [string]$r.DestinationPrefix"
            ))?;
            let fields: Vec<_> = route.split(',').collect();
            ensure!(fields.len() == 3, "Cannot determine transport route");
            let physical: u32 = fields[0].parse()?;
            let next: Ipv4Addr = fields[1].parse()?;
            if fields[2] != format!("{gateway}/32") {
                powershell(&format!(
                    "$ErrorActionPreference='Stop'; New-NetRoute -DestinationPrefix '{gateway}/32' -InterfaceIndex {physical} -NextHop '{next}' -RouteMetric 1 -PolicyStore ActiveStore | Out-Null"
                ))?;
                out.bypass = Some((gateway, physical, next));
            }
            Ok(out)
        }
        pub fn configure(&self, mode: &ModeConfig) -> Result<()> {
            let index = self.index;
            let ip = mode.address;
            let mut script = format!(
                "$ErrorActionPreference='Stop'; Set-NetIPInterface -InterfaceIndex {index} -AddressFamily IPv4 -Dhcp Disabled -AutomaticMetric Disabled -InterfaceMetric 5 -NlMtuBytes 1400; New-NetIPAddress -InterfaceIndex {index} -AddressFamily IPv4 -IPAddress '{ip}' -PrefixLength 32 -PolicyStore ActiveStore | Out-Null; Set-DnsClient -InterfaceIndex {index} -RegisterThisConnectionsAddress $false"
            );
            if !mode.dns.is_empty() {
                let addresses = mode
                    .dns
                    .iter()
                    .map(|ip| format!("'{ip}'"))
                    .collect::<Vec<_>>()
                    .join(",");
                script.push_str(&format!("; Set-DnsClientServerAddress -InterfaceIndex {index} -ServerAddresses @({addresses})"));
            }
            // The source export blocks IPv6. Block it during the IPv4-only session.
            script.push_str(&format!(
                "; New-NetFirewallRule -Name '{}' -DisplayName '{}' -Direction Outbound -Action Block -RemoteAddress @('::/1','8000::/1') -Profile Any -PolicyStore ActiveStore | Out-Null",
                self.firewall, self.firewall
            ));
            for (address, prefix) in &mode.routes {
                let routes = if *prefix == 0 {
                    vec![
                        (Ipv4Addr::new(0, 0, 0, 0), 1),
                        (Ipv4Addr::new(128, 0, 0, 0), 1),
                    ]
                } else {
                    vec![(*address, *prefix)]
                };
                for (address, prefix) in routes {
                    script.push_str(&format!("; New-NetRoute -DestinationPrefix '{address}/{prefix}' -InterfaceIndex {index} -NextHop '0.0.0.0' -RouteMetric 1 -PolicyStore ActiveStore | Out-Null"));
                }
            }
            // New-NetIPAddress can return while IPv4 duplicate-address detection
            // is still running. Windows cannot select a source address for the
            // new routes until the address becomes Preferred.
            script.push_str(&format!(
                "; $deadline=(Get-Date).AddSeconds(10); do {{$ipState=Get-NetIPAddress -InterfaceIndex {index} -AddressFamily IPv4 -IPAddress '{ip}' -ErrorAction Stop; if ($ipState.AddressState -eq 'Duplicate') {{throw 'Negotiated VPN IPv4 address conflicts with an existing address'}}; if ($ipState.AddressState -eq 'Preferred' -and !$ipState.SkipAsSource) {{break}}; Start-Sleep -Milliseconds 100}} while ((Get-Date) -lt $deadline); if ($ipState.AddressState -ne 'Preferred' -or $ipState.SkipAsSource) {{throw 'VPN IPv4 source address did not become ready'}}"
            ));
            powershell(&script)?;
            Ok(())
        }
        pub fn receive(&self) -> Result<Option<Vec<u8>>> {
            Ok(self.session.try_receive()?.map(|p| p.bytes().to_vec()))
        }
        pub fn send(&self, data: &[u8]) -> Result<()> {
            let mut packet = self
                .session
                .allocate_send_packet(u16::try_from(data.len())?)?;
            packet.bytes_mut().copy_from_slice(data);
            self.session.send_packet(packet);
            Ok(())
        }
    }
    impl Drop for Adapter {
        fn drop(&mut self) {
            // Cleanup is attempted independently so one missing object does not skip the rest.
            let _ = powershell(&format!(
                "Get-NetRoute -InterfaceIndex {} -ErrorAction SilentlyContinue | Remove-NetRoute -Confirm:$false -ErrorAction SilentlyContinue; Remove-NetFirewallRule -Name '{}' -PolicyStore ActiveStore -ErrorAction SilentlyContinue; Set-DnsClientServerAddress -InterfaceIndex {} -ResetServerAddresses -ErrorAction SilentlyContinue; Get-NetIPAddress -InterfaceIndex {} -ErrorAction SilentlyContinue | Remove-NetIPAddress -Confirm:$false -ErrorAction SilentlyContinue",
                self.index, self.firewall, self.index, self.index
            ));
            if let Some((gateway, index, next)) = self.bypass {
                let _ = powershell(&format!(
                    "Remove-NetRoute -DestinationPrefix '{gateway}/32' -InterfaceIndex {index} -NextHop '{next}' -PolicyStore ActiveStore -Confirm:$false -ErrorAction SilentlyContinue"
                ));
            }
            let _ = self.session.shutdown();
            let _ = (&self.name, &self.adapter); // Ownership keeps the adapter alive through cleanup.
        }
    }
}
#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
pub fn require_admin() -> anyhow::Result<()> {
    anyhow::bail!("The packet adapter backend currently requires Windows x64")
}
