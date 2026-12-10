use crate::{
    config::{Credentials, Profile},
    diagnostics::{self, Event, EventSink, Level},
    esp::Esp,
    ike::{ChildSa, Ike},
    otp::{OtpProvider, Totp},
};
use anyhow::Result;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(windows)]
fn connect_once(
    profile: &Profile,
    credentials: &Credentials,
    dll: &Path,
    seconds: Option<u64>,
    stop: &Arc<AtomicBool>,
    otp: &mut dyn OtpProvider,
) -> Result<()> {
    use crate::network::Adapter;
    crate::network::require_admin()?;
    crate::network::verify_dll(dll)?;
    let mut ike = Ike::aggressive(profile)?;
    let result = (|| -> Result<()> {
        let mode = ike.authenticate(profile, credentials, otp)?;
        let child = ike.quick_mode(profile, mode.address)?;
        let adapter = Adapter::create(dll, *ike.peer.ip())?;
        let ChildSa {
            inbound,
            outbound,
            mut created,
            mut lifetime,
        } = child;
        let mut tx = Esp::new(outbound);
        let mut rx = Esp::new(inbound);
        let mut previous: Option<(Instant, Esp)> = None;
        adapter.configure(&mode)?;
        ike.socket.set_nonblocking(true)?;
        diagnostics::emit(Event::Connected {
            address: mode.address,
        });
        diagnostics::write(
            Level::Info,
            "VPN connected. Press Ctrl+C to disconnect and restore networking.",
        );
        diagnostics::write(
            Level::Debug,
            format!(
                "Tunnel IPv4 {}; DNS servers {}; negotiated routes {}; UDP transport {}",
                mode.address,
                mode.dns.len(),
                mode.routes.len(),
                ike.peer
            ),
        );
        let started = Instant::now();
        let mut last_keepalive = Instant::now();
        let mut last_stats = Instant::now();
        let mut tx_count = 0u64;
        let mut rx_count = 0u64;
        let mut dropped = 0u64;
        let mut sent_bytes = 0u64;
        let mut received_bytes = 0u64;
        let mut renewed_bytes = 0u64;
        let mut observer = crate::traffic::Observer::default();
        let mut buf = [0; 65536];
        while !stop.load(Ordering::SeqCst)
            && seconds.is_none_or(|s| started.elapsed() < Duration::from_secs(s))
        {
            if profile.dead_peer_detection {
                ike.tick_dpd()?;
            }
            anyhow::ensure!(
                ike.established.elapsed() < ike.lifetime.mul_f32(0.9),
                "IKE SA is approaching expiry; reconnect required"
            );
            if created.elapsed() > lifetime.mul_f32(0.8)
                || profile.esp_lifetime_kb.is_some_and(|kb| {
                    sent_bytes + received_bytes - renewed_bytes >= kb.saturating_mul(1000)
                })
            {
                renewed_bytes = sent_bytes + received_bytes;
                diagnostics::write(Level::Info, "Renewing the IPsec child SA.");
                ike.socket.set_nonblocking(false)?;
                ike.socket.set_read_timeout(Some(Duration::from_secs(4)))?;
                let child = ike.quick_mode(profile, mode.address)?;
                previous = Some((Instant::now(), rx));
                rx = Esp::new(child.inbound);
                tx = Esp::new(child.outbound);
                created = child.created;
                lifetime = child.lifetime;
                ike.socket.set_nonblocking(true)?;
            }
            if previous
                .as_ref()
                .is_some_and(|(time, _)| time.elapsed() > Duration::from_secs(60))
            {
                previous = None;
            }
            let mut work = false;
            for _ in 0..128 {
                let Some(packet) = adapter.receive()? else {
                    break;
                };
                work = true;
                if packet.len() < 20
                    || packet[0] >> 4 != 4
                    || packet[12..16] != mode.address.octets()
                {
                    dropped += 1;
                    continue;
                }
                if diagnostics::verbose()
                    && let Some(message) = observer.observe(&packet)
                {
                    diagnostics::write(Level::Debug, message);
                }
                ike.socket.send(&tx.encode(&packet)?)?;
                sent_bytes += packet.len() as u64;
                tx_count += 1;
            }
            for _ in 0..128 {
                let n = match ike.socket.recv(&mut buf) {
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) => return Err(e.into()),
                };
                work = true;
                let bytes = &buf[..n];
                if bytes == [0xff] {
                    continue;
                }
                if bytes.starts_with(&[0; 4]) {
                    ike.handle_ike(&bytes[4..])?;
                    continue;
                }
                let packet = if bytes.len() >= 4 && bytes[..4] == rx.keys.spi.to_be_bytes() {
                    rx.decode(bytes)
                } else if let Some((_, old)) = &mut previous {
                    old.decode(bytes)
                } else {
                    dropped += 1;
                    continue;
                };
                match packet {
                    Ok(packet) if packet[16..20] == mode.address.octets() => {
                        adapter.send(&packet)?;
                        rx_count += 1;
                        received_bytes += packet.len() as u64;
                    }
                    _ => dropped += 1,
                }
            }
            if last_keepalive.elapsed() > Duration::from_secs(5) {
                ike.socket.send(&[0xff])?;
                last_keepalive = Instant::now();
            }
            if last_stats.elapsed() > Duration::from_secs(1) {
                diagnostics::emit(Event::Stats {
                    elapsed: started.elapsed(),
                    sent: sent_bytes,
                    received: received_bytes,
                    rejected: dropped,
                });
                last_stats = Instant::now();
            }
            if !work {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        diagnostics::write(
            Level::Info,
            format!(
                "Disconnecting. Packets: sent {tx_count}, received {rx_count}, rejected {dropped}."
            ),
        );
        drop(adapter);
        Ok(())
    })();
    let _ = ike.disconnect();
    result
}

#[cfg(not(windows))]
fn connect_once(
    _profile: &Profile,
    _credentials: &Credentials,
    _dll: &Path,
    _seconds: Option<u64>,
    _stop: &Arc<AtomicBool>,
    _otp: &mut dyn OtpProvider,
) -> Result<()> {
    anyhow::bail!("The packet adapter backend currently requires Windows x64")
}

/// Retry count means retries after the initial attempt. Zero disables retries.
#[derive(Clone, Copy, Debug)]
pub struct RetryPolicy {
    pub max_retries: u32,
}
impl Default for RetryPolicy {
    fn default() -> Self {
        Self { max_retries: 10 }
    }
}
impl RetryPolicy {
    pub fn delay(&self, retry: u32) -> Duration {
        Duration::from_millis(u64::from(retry.clamp(1, 10)) * 500)
    }
}
/// Library-owned connection state; front ends own signal handling and OTP prompts.
pub struct ConnectOptions {
    pub stop: Arc<AtomicBool>,
    pub events: EventSink,
    pub verbose: bool,
    pub retry: RetryPolicy,
    pub seconds: Option<u64>,
    pub manual_otp: Box<dyn FnMut() -> Result<zeroize::Zeroizing<String>> + Send>,
}
impl Default for ConnectOptions {
    fn default() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            events: Arc::new(|event| {
                if let Event::Log(entry) = event {
                    log::log!(entry.level, "{}", entry.message);
                }
            }),
            verbose: false,
            retry: RetryPolicy::default(),
            seconds: None,
            manual_otp: Box::new(|| {
                anyhow::bail!(
                    "Gateway requests OTP; configure a URI or supply a manual OTP provider"
                )
            }),
        }
    }
}
pub fn connect(
    profile: &Profile,
    credentials: &Credentials,
    dll: &Path,
    seconds: Option<u64>,
) -> Result<()> {
    connect_with_options(
        profile,
        credentials,
        dll,
        ConnectOptions {
            seconds,
            ..Default::default()
        },
    )
}
/// Blocks until disconnected, cancelled, or retries exhausted. Call from a worker thread.
/// All attempts complete network cleanup before retrying. Cancellation also interrupts backoff.
pub fn connect_with_options(
    profile: &Profile,
    credentials: &Credentials,
    dll: &Path,
    mut options: ConnectOptions,
) -> Result<()> {
    anyhow::ensure!(
        options.retry.max_retries <= 10000,
        "Maximum retries must be 0..10000"
    );
    #[cfg(windows)]
    {
        crate::network::require_admin()?;
        crate::network::verify_dll(dll)?;
    }
    let context = diagnostics::Context {
        sink: options.events.clone(),
        stop: options.stop.clone(),
        verbose: options.verbose,
    };
    let mut totp = if credentials.otp_uri.trim().is_empty() {
        None
    } else {
        Some(Totp::parse(&credentials.otp_uri)?)
    };
    diagnostics::scoped(context, || {
        let result = (|| {
            for attempt in 0..=options.retry.max_retries {
                if options.stop.load(Ordering::Acquire) {
                    return Ok(());
                }
                diagnostics::emit(Event::Connecting {
                    attempt: attempt + 1,
                });
                diagnostics::write(
                    Level::Info,
                    format!(
                        "Connecting to {}:{}; attempt {}",
                        profile.server,
                        profile.port,
                        attempt + 1
                    ),
                );
                diagnostics::write(
                    Level::Debug,
                    format!(
                        "IKEv1 aggressive; DH {}; PFS {}; phase1 proposals {}; phase2 proposals {}; lifetime {}s/{}s",
                        profile.group,
                        profile.pfs,
                        profile.ike.len(),
                        profile.esp.len(),
                        profile.ike_lifetime,
                        profile.esp_lifetime
                    ),
                );
                let provider: &mut dyn OtpProvider = match totp.as_mut() {
                    Some(totp) => totp,
                    None => &mut options.manual_otp,
                };
                match connect_once(
                    profile,
                    credentials,
                    dll,
                    options.seconds,
                    &options.stop,
                    provider,
                ) {
                    Ok(()) => return Ok(()),
                    Err(_) if options.stop.load(Ordering::Acquire) => return Ok(()),
                    Err(error) => {
                        diagnostics::write(Level::Error, format!("Connection failed: {error:#}"));
                        if attempt == options.retry.max_retries {
                            return Err(error);
                        }
                        let delay = options.retry.delay(attempt + 1);
                        diagnostics::emit(Event::Retry {
                            attempt: attempt + 1,
                            delay,
                        });
                        diagnostics::write(
                            Level::Warn,
                            format!(
                                "Retry {}/{} in {} ms",
                                attempt + 1,
                                options.retry.max_retries,
                                delay.as_millis()
                            ),
                        );
                        let deadline = Instant::now() + delay;
                        while Instant::now() < deadline && !options.stop.load(Ordering::Acquire) {
                            std::thread::sleep(
                                Duration::from_millis(25)
                                    .min(deadline.saturating_duration_since(Instant::now())),
                            );
                        }
                    }
                }
            }
            Ok(())
        })();
        diagnostics::emit(Event::Disconnected);
        result
    })
}
#[cfg(test)]
mod retry_tests {
    use super::*;
    #[test]
    fn linear_backoff_caps_at_five_seconds() {
        let policy = RetryPolicy::default();
        assert_eq!(policy.max_retries, 10);
        for (n, ms) in [
            (1, 500),
            (2, 1000),
            (9, 4500),
            (10, 5000),
            (11, 5000),
            (u32::MAX, 5000),
        ] {
            assert_eq!(policy.delay(n), Duration::from_millis(ms));
        }
    }
}
