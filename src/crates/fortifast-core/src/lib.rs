//! Reusable FortiFast IPsec engine. No signal handlers or UI are installed by this library.
//! Use `client::connect_with_options` on a worker thread and supply cancellation, events and OTP.
//!
//! ```no_run
//! use fortifast_core::{client::{connect_with_options, ConnectOptions}, config::{Credentials, Profile}};
//! use std::{path::Path, sync::{Arc, atomic::{AtomicBool, Ordering}}};
//! # fn example() -> anyhow::Result<()> {
//! let credentials = Credentials::load(Path::new("config.toml"))?;
//! let profile = Profile::load(Path::new("export.conf"), &credentials.config_password, None)?;
//! let stop = Arc::new(AtomicBool::new(false));
//! let cancellation = stop.clone();
//! let options = ConnectOptions { stop, events: Arc::new(|event| {
//!     // Forward events to a channel or application event loop.
//!     let _ = event;
//! }), ..Default::default() };
//! std::thread::spawn(move || {
//!     connect_with_options(&profile, &credentials, Path::new("wintun.dll"), options)
//! });
//! // When the application requests disconnect:
//! cancellation.store(true, Ordering::Release);
//! # Ok(()) }
//! ```
pub mod client;
pub mod config;
pub mod crypto;
pub mod diagnostics;
pub mod esp;
pub mod ike;
pub mod network;
pub mod otp;
pub mod profile;
pub mod traffic;
mod wire;
