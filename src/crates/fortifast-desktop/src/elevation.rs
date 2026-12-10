use anyhow::{Result, ensure};
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::UI::{
    Shell::{IsUserAnAdmin, ShellExecuteW},
    WindowsAndMessaging::SW_SHOWNORMAL,
};
pub fn is_elevated() -> bool {
    // SAFETY: IsUserAnAdmin queries the current process token without mutating it.
    unsafe { IsUserAnAdmin() != 0 }
}

/// The profile is already stored with DPAPI; pass only its numeric ID across UAC.
pub fn relaunch_if_needed(profile: u64) -> Result<bool> {
    if is_elevated() {
        return Ok(false);
    }
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<_>>();
    let executable = wide(std::env::current_exe()?.as_os_str());
    let arguments = wide(std::ffi::OsStr::new(&format!("--connect {profile}")));
    let verb = wide(std::ffi::OsStr::new("runas"));
    // SAFETY: All strings remain null-terminated and live for the synchronous ShellExecute call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            executable.as_ptr(),
            arguments.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    ensure!(
        result > 32,
        "Administrator elevation was cancelled or failed; connection was not started"
    );
    Ok(true)
}
