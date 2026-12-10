use anyhow::Result;
use clap::{Parser, Subcommand};
use config::{Credentials, Profile};
use fortifast_core::{client, config, esp, ike, network, otp};
use std::path::PathBuf;

#[derive(Clone, Copy, clap::ValueEnum)]
enum Color {
    Auto,
    Always,
    Never,
}
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[arg(long, default_value = "config.toml", global = true)]
    credentials: PathBuf,
    #[arg(long, global = true)]
    profile: Option<String>,
    /// Include tunnel destinations and observable plaintext DNS queries.
    #[arg(short, long, global = true)]
    verbose: bool,
    #[arg(long, global = true, value_enum, default_value = "auto")]
    color: Color,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Import and integrity-check config without printing secrets or changing networking.
    Inspect { config: PathBuf },
    /// Print the current TOTP (explicit secret output).
    Otp,
    /// Authenticate and establish an IPsec SA without changing host routes or creating an adapter.
    Probe {
        config: PathBuf,
        #[arg(long)]
        data: bool,
        #[arg(long)]
        target: Option<String>,
    },
    /// Connect Windows through a signed Wintun adapter. Requires administrator rights.
    Connect {
        config: PathBuf,
        #[arg(long)]
        wintun: Option<PathBuf>,
        #[arg(long)]
        seconds: Option<u64>,
        /// Retries after the initial attempt (500 ms linear steps, capped at 5 s).
        #[arg(long, default_value_t = 10)]
        max_retries: u32,
    },
}
fn prompt_secret(
    prompt: &'static str,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<zeroize::Zeroizing<String>> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let result = rpassword::prompt_password(prompt).map(zeroize::Zeroizing::new);
        let _ = tx.send(result);
    });
    loop {
        anyhow::ensure!(
            !stop.load(std::sync::atomic::Ordering::Acquire),
            "Authentication entry cancelled"
        );
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(value) => return Ok(value?),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => anyhow::bail!("Authentication prompt closed"),
        }
    }
}
fn main() -> Result<()> {
    let cli = Cli::parse();
    env_logger::Builder::new()
        .write_style(match cli.color {
            Color::Auto => env_logger::WriteStyle::Auto,
            Color::Always => env_logger::WriteStyle::Always,
            Color::Never => env_logger::WriteStyle::Never,
        })
        .filter_level(if cli.verbose {
            log::LevelFilter::Debug
        } else {
            log::LevelFilter::Info
        })
        .format_timestamp_millis()
        .init();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let signal = stop.clone();
    ctrlc::set_handler(move || signal.store(true, std::sync::atomic::Ordering::Release))?;
    let load_profile = |path: &std::path::Path, credentials: &Credentials| -> Result<Profile> {
        if path.extension().is_some_and(|s| s == "toml") {
            fortifast_core::profile::ManualProfile::load(path)?.build()
        } else {
            Profile::load(path, &credentials.config_password, cli.profile.as_deref())
        }
    };
    let mut credentials = Credentials::load(&cli.credentials)?;
    if credentials.vpn_password.is_empty()
        && matches!(
            &cli.command,
            Command::Connect { .. } | Command::Probe { .. }
        )
    {
        credentials.vpn_password = prompt_secret("VPN password: ", stop.clone())?.to_string();
    }
    match cli.command {
        Command::Inspect { config } => {
            let p = load_profile(&config, &credentials)?;
            if !credentials.otp_uri.is_empty() {
                let _ = otp::Totp::parse(&credentials.otp_uri)?;
            }
            log::info!("Profile validated; settings loaded without printing secrets.");
            log::info!("Profile: {}", p.name);
            log::info!(
                "IKEv1 aggressive / XAuth / NAT-T; DH {}; PFS {}; {} IKE proposals; {} ESP proposals; {} IPv4 routes.",
                p.group,
                p.pfs,
                p.ike.len(),
                p.esp.len(),
                p.routes.len()
            );
        }
        Command::Otp => println!("{}", *otp::Totp::parse(&credentials.otp_uri)?.now()?),
        Command::Connect {
            config,
            wintun,
            seconds,
            max_retries,
        } => {
            let profile = load_profile(&config, &credentials)?;
            #[cfg(windows)]
            let dll = wintun.map_or_else(network::default_dll, Ok)?;
            #[cfg(not(windows))]
            let dll = wintun.unwrap_or_default();
            client::connect_with_options(
                &profile,
                &credentials,
                &dll,
                client::ConnectOptions {
                    stop: stop.clone(),
                    verbose: cli.verbose,
                    seconds,
                    retry: client::RetryPolicy { max_retries },
                    manual_otp: Box::new(move || prompt_secret("VPN OTP: ", stop.clone())),
                    ..Default::default()
                },
            )?;
        }
        Command::Probe {
            config,
            data,
            target,
        } => {
            let profile = load_profile(&config, &credentials)?;
            let mut otp: Box<dyn otp::OtpProvider> = if credentials.otp_uri.is_empty() {
                Box::new(move || prompt_secret("VPN OTP: ", stop.clone()))
            } else {
                Box::new(otp::Totp::parse(&credentials.otp_uri)?)
            };
            let mut ike = ike::Ike::aggressive(&profile)?;
            let result = (|| -> Result<()> {
                let mode = ike.authenticate(&profile, &credentials, otp.as_mut())?;
                let child = ike.quick_mode(&profile, mode.address)?;
                if let Some(target) = target {
                    use std::net::{SocketAddr, ToSocketAddrs};
                    use std::time::{Duration, Instant};
                    let address = format!("{target}:443")
                        .to_socket_addrs()?
                        .find_map(|a| {
                            if let SocketAddr::V4(a) = a {
                                Some(*a.ip())
                            } else {
                                None
                            }
                        })
                        .ok_or_else(|| anyhow::anyhow!("Target has no IPv4 address"))?;
                    let probe = esp::TcpProbe::new(mode.address, address)?;
                    let mut tx = esp::Esp::new(child.outbound);
                    let mut rx = esp::Esp::new(child.inbound);
                    ike.socket
                        .set_read_timeout(Some(Duration::from_millis(250)))?;
                    let deadline = Instant::now() + Duration::from_secs(16);
                    let mut next_send = Instant::now();
                    let mut success = false;
                    let mut buf = [0; 65536];
                    while Instant::now() < deadline {
                        if Instant::now() >= next_send {
                            ike.socket.send(&tx.encode(&probe.syn())?)?;
                            next_send = Instant::now() + Duration::from_secs(2);
                        }
                        let n = match ike.socket.recv(&mut buf) {
                            Ok(n) => n,
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                                ) =>
                            {
                                continue;
                            }
                            Err(e) => return Err(e.into()),
                        };
                        if buf[..n].starts_with(&[0; 4]) {
                            ike.handle_ike(&buf[4..n])?;
                            continue;
                        }
                        if let Ok(ip) = rx.decode(&buf[..n])
                            && let Some((accepted, rst)) = probe.response(&ip)?
                        {
                            ike.socket.send(&tx.encode(&rst)?)?;
                            anyhow::ensure!(
                                accepted,
                                "Encrypted response verified, but the target rejected TCP port 443"
                            );
                            success = true;
                            break;
                        }
                    }
                    anyhow::ensure!(
                        success,
                        "No authenticated HTTPS TCP response from the target through ESP"
                    );
                    log::info!(
                        "Encrypted data path verified: received authenticated TCP SYN-ACK from {target}:443 through IPsec."
                    );
                } else if data {
                    use std::time::{Duration, Instant};
                    let dns = *mode.dns.first().ok_or_else(|| {
                        anyhow::anyhow!("Gateway supplied no DNS server for packet test")
                    })?;
                    let mut tx = esp::Esp::new(child.outbound);
                    let mut rx = esp::Esp::new(child.inbound);
                    let (id, packet) = esp::dns_probe(mode.address, dns)?;
                    ike.socket.send(&tx.encode(&packet)?)?;
                    let deadline = Instant::now() + Duration::from_secs(16);
                    let mut verified = false;
                    let mut received = 0;
                    let mut last_error = None;
                    let mut next_send = Instant::now() + Duration::from_secs(2);
                    ike.socket
                        .set_read_timeout(Some(Duration::from_millis(250)))?;
                    let mut buf = [0; 65536];
                    while Instant::now() < deadline {
                        if Instant::now() >= next_send {
                            ike.socket.send(&tx.encode(&packet)?)?;
                            next_send = Instant::now() + Duration::from_secs(2);
                        }
                        let n = match ike.socket.recv(&mut buf) {
                            Ok(n) => n,
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                                ) =>
                            {
                                continue;
                            }
                            Err(e) => return Err(e.into()),
                        };
                        if buf[..n].starts_with(&[0; 4]) {
                            ike.handle_ike(&buf[4..n])?;
                            continue;
                        }
                        if buf[..n] == [0xff] {
                            continue;
                        }
                        received += 1;
                        match rx.decode(&buf[..n]) {
                            Ok(ip) => {
                                if esp::is_dns_response(&ip, id, dns, mode.address)? {
                                    verified = true;
                                    break;
                                }
                            }
                            Err(e) => last_error = Some(e.to_string()),
                        }
                    }
                    anyhow::ensure!(
                        verified,
                        "No authenticated DNS response through ESP; {received} ESP/keepalive datagrams; last packet error: {}",
                        last_error.as_deref().unwrap_or("none")
                    );
                    log::info!(
                        "Encrypted data path verified: DNS query and authenticated ESP response succeeded."
                    );
                }
                log::info!(
                    "Authenticated IKE, XAuth, Mode Config and IPsec Quick Mode successfully. No adapter or host routes were changed."
                );
                Ok(())
            })();
            let _ = ike.disconnect();
            result?;
        }
    }
    Ok(())
}
