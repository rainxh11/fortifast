//! A per-user lock and a signal that only asks the UI to come forward.
use crate::store::data_dir;
use anyhow::{Result, bail, ensure};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{LocalFree, WAIT_OBJECT_0},
    Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES,
    },
    System::Threading::{
        CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
    },
    UI::WindowsAndMessaging::AllowSetForegroundWindow,
};

pub struct Instance {
    _lock: File,
    event: OwnedHandle,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

fn event_name(pid: u32) -> Vec<u16> {
    format!("Local\\FortiFast.Activate.{pid}")
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

fn create_event(pid: u32) -> Result<OwnedHandle> {
    // The medium label lets the same user reopen an elevated instance. The token's
    // default DACL still controls access and the event accepts no data.
    let label: Vec<_> = "S:(ML;;NW;;;ME)".encode_utf16().chain(Some(0)).collect();
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: SDDL is NUL terminated and the output points to writable storage.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            label.as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    ensure!(converted != 0, std::io::Error::last_os_error());
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: The descriptor stays valid until CreateEventW returns and is then freed.
    unsafe {
        let event = CreateEventW(&attributes, 0, 0, event_name(pid).as_ptr());
        let error = std::io::Error::last_os_error();
        LocalFree(descriptor);
        if event.is_null() {
            return Err(error.into());
        }
        Ok(OwnedHandle::from_raw_handle(event))
    }
}

impl Instance {
    pub fn acquire(elevation_handoff: bool) -> Result<Option<Self>> {
        let dir = data_dir()?;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("instance.lock");
        // Use a second file for the PID because Win32 denies reads of locked byte ranges.
        let pid_file = dir.join("instance.pid");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let timeout = Instant::now() + Duration::from_secs(if elevation_handoff { 12 } else { 3 });
        loop {
            match lock.try_lock() {
                Ok(()) => {
                    let pid = std::process::id();
                    let event = create_event(pid)?;
                    let mut file = OpenOptions::new()
                        .write(true)
                        .create(true)
                        .truncate(true)
                        .open(&pid_file)?;
                    file.write_all(pid.to_string().as_bytes())?;
                    return Ok(Some(Self {
                        _lock: lock,
                        event,
                        stop: Arc::new(AtomicBool::new(false)),
                        worker: None,
                    }));
                }
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(error) => return Err(error.into()),
            }
            if !elevation_handoff && let Ok(file) = File::open(&pid_file) {
                let mut value = String::new();
                if file.take(16).read_to_string(&mut value).is_ok()
                    && let Ok(pid) = value.trim().parse::<u32>()
                    && signal(pid)
                {
                    return Ok(None);
                }
            }
            if Instant::now() >= timeout {
                bail!("Could not reach the existing FortiFast instance");
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    pub fn activations(&mut self) -> Result<async_channel::Receiver<()>> {
        let (tx, rx) = async_channel::bounded(1);
        let event = self.event.try_clone()?;
        let stop = self.stop.clone();
        self.worker = Some(std::thread::spawn(move || {
            // SAFETY: This worker owns the duplicated handle throughout its wait.
            while unsafe { WaitForSingleObject(event.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0
                && !stop.load(Ordering::Acquire)
            {
                let _ = tx.try_send(());
            }
        }));
        Ok(rx)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // SAFETY: The event remains owned until the worker has exited.
        unsafe {
            SetEvent(self.event.as_raw_handle());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn signal(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: The event name is NUL terminated. A successful open returns an owned handle.
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, event_name(pid).as_ptr());
        if event.is_null() {
            return false;
        }
        let event = OwnedHandle::from_raw_handle(event);
        AllowSetForegroundWindow(pid);
        SetEvent(event.as_raw_handle()) != 0
    }
}
