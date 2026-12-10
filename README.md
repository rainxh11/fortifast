<p align="center"><img src="src/docs/images/logo.png" width="112" alt="FortiFast logo"></p>
<h1 align="center">FortiFast</h1>
<p align="center">A lightweight IPsec VPN client with a desktop app, a headless CLI, and a reusable Rust core.</p>
<p align="center">
  <a href="https://github.com/rainxh11/fortifast/releases/latest">Download for Windows</a> ·
  <a href="#headless-cli">CLI guide</a> ·
  <a href="#rust-library">Rust library</a> ·
  <a href="#todo">Roadmap</a>
</p>

![FortiFast connected to an example VPN](src/docs/images/dashboard.png)

FortiFast connects to compatible FortiGate IPsec gateways using a Rust IKE/ESP implementation and the signed Wintun driver. Import an existing FortiClient export, enter a profile manually, and connect from the desktop or terminal. Optional TOTP generation handles OTP challenges automatically.

The current release supports Windows x64 and IKEv1 aggressive mode with a pre-shared key, XAuth, Mode Config, NAT traversal, and IPv4 ESP. Linux and SSL VPN support are [planned](#todo).

## Why FortiFast exists

FortiFast grew out of daily frustration with the official FortiClient Windows app. Its footprint, occasional freezes, and cumbersome IPsec sign-in flow made routine VPN use harder than it needed to be, particularly when OTP-based two-factor authentication was involved.

There was also a much less obvious problem. In the Windows setup that motivated this project, IPsec required enabling the **FortiClient NDIS 6.3 Packet Filter Driver** on the physical network adapter. With that filter enabled, download speeds plateaued around **600 Mbps** on a **1 Gbps+** connection, including while the VPN was disconnected. Finding the connection between the filter and the slowdown took hours of troubleshooting, and the author could not find documentation explaining the behavior.

That is the author's experience with a particular installation. FortiFast was built to provide a small, scriptable client with automatic OTP handling and a network path through Wintun that works with the FortiClient filter disabled.

## Fortinet VPN Client vs FortiFast

| Capability | Fortinet VPN Client | FortiFast |
| --- | --- | --- |
| Entire Windows app footprint | **361.71 MiB** across the installed FortiClient 7.4.3.4726 directory | **16.80 MiB** for the complete desktop bundle, including CLI, driver, documentation, and licenses. **6.09 MiB** for the CLI bundle |
| Desktop app | Yes | Yes, built with GPUiKit |
| Headless mode | Version and edition dependent. Newer standalone clients have a documented Windows CLI. Some Tools packages include a separate SSL command-line client | Dedicated `fortifast-headless` executable using the same engine as the desktop |
| Automatic OTP input | Manual token entry or push, depending on deployment. The referenced guides do not document importing an `otpauth://` seed to generate and submit TOTP codes | Built-in TOTP generation and challenge response, with optional manual entry |
| Import FortiClient configuration | Yes | Yes, including supported password-protected EncX secret fields |
| IPsec on Linux | Version and deployment dependent. FortiClient 7.4.3 documents a restriction on creating personal IPsec tunnels on Linux | [**PLANNED**](#todo) |
| SSL VPN | Available in supported client and gateway versions | [**PLANNED**](#todo) |
| Reusable Rust API | No documented public Rust crate | `fortifast-core` through a Git or path dependency |
| FortiClient packet filter | Used by the Windows installation described above | Uses signed Wintun and works with that filter disabled |

Sizes are uncompressed file totals measured on December 10, 2026. FortiClient's figure covers its installation directory and excludes files installed elsewhere in Windows. FortiFast totals cover every file in each portable archive. Throughput depends on the machine, gateway, and network.

Fortinet features vary across releases and managed or standalone editions. The table uses the installed Windows 7.4.3 build for size and the linked documentation for feature availability. [Windows standalone CLI](https://docs.fortinet.com/document/forticlient/7.4.7/forticlient-standalone-user-guide/95591/forticlient-standalone-windows-cli-commands), [Tools and SSL command-line client](https://docs.fortinet.com/document/forticlient/latest/windows-release-notes/503596/installation-information), [FortiClient 7.4.3 Administration Guide](https://fortinetweb.s3.amazonaws.com/docs.fortinet.com/v2/attachments/0b40a9f1-fdca-11ef-b13a-ca4255feedd9/FortiClient_7.4.3_Administration_Guide.pdf).

## Screenshots

### Profiles

![Saved VPN profiles with editing and connection controls](src/docs/images/profiles.png)

### Verbose logs

![Colored verbose logs in Fantasque Sans Mono Nerd Font](src/docs/images/logs.png)

Screenshots use synthetic profiles, example addresses, and simulated session data.

## Download and desktop setup

Download an archive and its `.sha256` file from [GitHub Releases](https://github.com/rainxh11/fortifast/releases/latest).

| Archive | Contents |
| --- | --- |
| `fortifast-desktop-v0.2.0-windows-x64.zip` | Desktop app, headless CLI, Wintun, example configuration, README, and `licenses/` |
| `fortifast-cli-v0.2.0-windows-x64.zip` | Headless CLI, Wintun, example configuration, README, and `licenses/` |

Verify the downloaded archive with PowerShell, then extract it to a writable folder. Keep `wintun.dll` beside the executables.

```powershell
$archive = '.\fortifast-desktop-v0.2.0-windows-x64.zip'
$expected = ((Get-Content "$archive.sha256") -split '\s+')[0]
$actual = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
if ($actual -ne $expected) { throw 'Archive checksum mismatch' }
```

1. Run `fortifast-desktop.exe`.
2. Choose **Add profile** and either **Manual setup** or **Import FortiClient config**.
3. For an import, select the export and enter its password. Enter the exact profile name when selecting from an export with multiple profiles.
4. Enter the VPN password, or leave it empty to be prompted when connecting.
5. Optionally add an OTP URI, load a QR image, or use **Scan screen** to read a QR code locally. Leave OTP empty for manual challenge entry.
6. Save the profile and select **Connect**. The desktop requests administrator rights when needed to create the adapter and configure routes.

Profiles are encrypted with Windows account-bound DPAPI in `%LOCALAPPDATA%\FortiFast\profiles.dat`. Screen scanning reads only the marked region locally. Each profile can connect automatically when the app launches and retry failures. Retries default to 10, with 500 ms linear increments capped at 5 seconds.

**Minimize** sends the window to the taskbar. **Close** hides it in the tray while the connection continues. Use **Quit FortiFast** in the tray menu to disconnect and exit. Launching the app again brings the existing window forward, and its last height is restored.

## Headless CLI

### Configure credentials

Open a terminal in the extracted folder and copy the example credential file.

```powershell
Copy-Item .\config.example.toml .\config.toml
```

Edit `config.toml` with your own values. Keep this file private.

```toml
config_password = "your-export-password"
vpn_password = "your-vpn-password"
otp_uri = ""
```

Set `otp_uri` to your `otpauth://totp/...` URI to generate and submit OTP codes automatically when challenged. Leave it empty to enter a code manually. Leave `vpn_password` empty for a password prompt. OTP configuration is optional for gateways that do not request it.

### Import and inspect

Use an exported FortiClient configuration, such as `vpn-export.conf`. Inspection checks supported settings and secret-field integrity without creating an adapter or changing routes.

```powershell
.\fortifast-headless.exe inspect .\vpn-export.conf

# Select a named profile and a separate credential file.
.\fortifast-headless.exe inspect .\vpn-export.conf `
  --profile 'Work VPN' --credentials .\config.toml
```

The importer supports XML exports containing EncX-encrypted fields. Whole-file encrypted exports and unsupported VPN modes are rejected.

### Connect

Run connection commands from an **administrator terminal**. Press **Ctrl+C** to disconnect and allow networking cleanup to finish.

```powershell
.\fortifast-headless.exe connect .\vpn-export.conf

# Detailed negotiation, observable DNS names, and outbound destinations.
.\fortifast-headless.exe connect .\vpn-export.conf --verbose

# A bounded session with no retries.
.\fortifast-headless.exe connect .\vpn-export.conf --seconds 60 --max-retries 0

# A manual profile containing gateway, username, PSK, and proposals.
.\fortifast-headless.exe connect .\manual.example.toml
```

Logs include timestamped negotiation, authentication, connection, and retry details. `--verbose` adds unique outbound IP/protocol/port destinations and plaintext DNS question names observed inside the tunnel. Encrypted DNS and application traffic limit which domain names can be identified. Passwords, PSKs, OTP seeds, and packet bodies are excluded from logs.

| Option | Purpose |
| --- | --- |
| `--credentials PATH` | Credential TOML file, defaulting to `config.toml` |
| `--profile NAME` | Select a profile from an export |
| `-v`, `--verbose` | Detailed negotiation and observable traffic metadata |
| `--color auto\|always\|never` | Control ANSI log colors |
| `connect --seconds N` | Bound the connected session duration |
| `connect --max-retries N` | Retries after the first attempt, defaulting to 10 |
| `connect --wintun PATH` | Explicit path to the pinned official Wintun DLL |

Additional commands support diagnostics and OTP generation.

```powershell
.\fortifast-headless.exe --help
.\fortifast-headless.exe connect --help
.\fortifast-headless.exe probe .\vpn-export.conf
.\fortifast-headless.exe probe .\vpn-export.conf --target service.example.com
.\fortifast-headless.exe otp
```

`probe` negotiates IPsec without installing an adapter or changing host routes. `--target` additionally tests encrypted TCP traffic to the target's HTTPS port. The `otp` command explicitly prints the current OTP code.

## Rust library

`fortifast-core` powers both frontends. Until the [official crates.io release](#todo), use the Git repository or a local checkout.

```toml
[dependencies]
anyhow = "1"
fortifast-core = { git = "https://github.com/rainxh11/fortifast", tag = "v0.2.0" }
```

For local development, replace the Git dependency with a path dependency.

```toml
fortifast-core = { path = "../fortifast/src/crates/fortifast-core" }
```

The connection API blocks for the session lifetime. Run it on a worker thread, handle structured events, and join the worker after requesting cancellation so cleanup can finish. Supply an absolute path to the released `wintun.dll` and run the host application with administrator rights.

```rust
use anyhow::{anyhow, Result};
use fortifast_core::{
    client::{connect_with_options, ConnectOptions},
    config::{Credentials, Profile},
    diagnostics::Event,
};
use std::{
    path::Path,
    sync::{atomic::{AtomicBool, Ordering}, Arc},
};

fn main() -> Result<()> {
    let credentials = Credentials::load(Path::new("config.toml"))?;
    let profile = Profile::load(
        Path::new("vpn-export.conf"),
        &credentials.config_password,
        Some("Work VPN"),
    )?;
    let dll = std::env::current_dir()?.join("wintun.dll");
    let stop = Arc::new(AtomicBool::new(false));
    let options = ConnectOptions {
        stop: stop.clone(),
        events: Arc::new(|event| match event {
            Event::Connected { address } => println!("Connected with {address}"),
            Event::Log(entry) => println!("{} {}", entry.level, entry.message),
            _ => {}
        }),
        ..Default::default()
    };
    let worker = std::thread::spawn(move || {
        connect_with_options(&profile, &credentials, &dll, options)
    });

    println!("Press Enter to disconnect.");
    let mut input = String::new();
    let input_result = std::io::stdin().read_line(&mut input);
    stop.store(true, Ordering::Release);
    let session_result = worker.join().map_err(|_| anyhow!("VPN worker panicked"))?;
    input_result?;
    session_result?;
    Ok(())
}
```

Build a manual profile with `profile::ManualProfile::load(path)?.build()` or `ManualProfile::from_import(&profile)`. `ConnectOptions` exposes retry policy, optional session duration, verbose metadata, events, and a manual OTP callback. A configured OTP URI generates codes automatically. To collect codes through your own interface, leave the URI empty and supply `manual_otp`, returning `Result<zeroize::Zeroizing<String>>`.

The core installs no signal handler and presents no prompts. The host owns user interaction, cancellation, and worker lifetime. Events report connection attempts, retries, connected and disconnected state, logs, the assigned IPv4 address, and periodic traffic counters.

## Build from source

Install the Rust MSVC toolchain and Visual Studio C++ Build Tools with the Windows SDK, then run from the repository root.

```powershell
git clone https://github.com/rainxh11/fortifast.git
cd fortifast
.\src\scripts\build.ps1
.\src\dist\fortifast-desktop.exe
```

The build script runs formatting, Clippy, and workspace tests, builds the release executables, and packages the pinned signed Wintun DLL. Redistribution licenses are placed under `src/dist/licenses/`.

```text
src/
  crates/fortifast-core/       Reusable IPsec, import, OTP, and event API
  crates/fortifast-headless/   Terminal application
  crates/fortifast-desktop/    GPUiKit desktop application
  docs/images/               Application screenshots and logo
  scripts/                    Build, packaging, and verification scripts
  vendor/gpui-pre-windows/     Windows GPUI integration and idle-frame patch
```

Create both release archives and their SHA-256 sidecars with the packaging script.

```powershell
.\src\scripts\package-release.ps1 -Version 0.2.0
```

Archives are written under the ignored `src/releases/` directory. Packaging uses an explicit file list and excludes local credentials, VPN exports, logs, and analysis artifacts.

## Current compatibility

- Windows x64, IKEv1 aggressive mode, PSK, generic XAuth, Mode Config, NAT-T, and IPv4 ESP.
- AES-128/AES-256, SHA-1/SHA-256, MODP groups 2/5/14, and ECP groups 19/20.
- Child-SA renewal, dead-peer detection, replay protection, PFS, and configurable proposals and lifetimes.
- Gateway-provided split routes take precedence over fallback IPv4 routes.
- IKEv2, Main mode, certificate authentication, SSO, seamless IKE reauthentication, and IPv6 tunneling are currently unsupported.

Full IKE expiry is handled through a clean reconnect, which creates a traffic gap. IPv6 is temporarily blocked during an IPv4 session. A normal disconnect restores networking. Forced termination or power loss can leave temporary network state until cleanup or reboot. Export and gateway compatibility should be checked for your deployment.

## TODO

- [ ] Linux support for the desktop GUI and headless CLI.
- [ ] SSL VPN support.
- [ ] VPN Gateway Docker image using FortiFast internally and exposing a WireGuard server.
- [ ] Official crate support through published crates.io packages.

## License

FortiFast's original code is licensed under the [MIT License](LICENSE). Bundled dependencies retain their own licenses. Binary distributions include a `licenses/` directory with the project license and third-party notices, including Wintun, embedded fonts, and the vendored GPUI Windows code.

FortiFast is an independent project. Fortinet, FortiClient, and FortiGate are trademarks of Fortinet, Inc.
