# GPUI Windows backend

This directory contains `gpui-pre-windows` 0.3.14 from [crates.io](https://crates.io/crates/gpui-pre-windows/0.3.14), under the [Apache License 2.0](LICENSE-APACHE).

mOTP modifies `platform.rs`, `events.rs`, and `window.rs` to park the Windows frame thread while all application windows are hidden or minimized. Opening or showing a window wakes the thread. Shutdown also wakes the worker so it can exit, and frames are requested only for visible windows.
