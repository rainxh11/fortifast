//! Structured session events shared by library, terminal and desktop clients.
use std::{
    cell::RefCell,
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

pub use log::Level;
#[derive(Clone, Debug)]
pub struct LogEntry {
    pub time: SystemTime,
    pub level: Level,
    pub message: String,
}
#[derive(Clone, Debug)]
pub enum Event {
    Log(LogEntry),
    Connecting {
        attempt: u32,
    },
    Retry {
        attempt: u32,
        delay: Duration,
    },
    Connected {
        address: Ipv4Addr,
    },
    Stats {
        elapsed: Duration,
        sent: u64,
        received: u64,
        rejected: u64,
    },
    Disconnected,
}
pub type EventSink = Arc<dyn Fn(Event) + Send + Sync>;
#[derive(Clone)]
pub(crate) struct Context {
    pub sink: EventSink,
    pub stop: Arc<AtomicBool>,
    pub verbose: bool,
}
thread_local! { static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) }; }
pub(crate) fn scoped<T>(context: Context, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<Context>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CONTEXT.with(|c| c.replace(self.0.take()));
        }
    }
    let _restore = Restore(CONTEXT.with(|c| c.replace(Some(context))));
    run()
}
pub fn emit(event: Event) {
    let sink = CONTEXT.with(|c| c.borrow().as_ref().map(|c| c.sink.clone()));
    if let Some(sink) = sink {
        sink(event);
    } else if let Event::Log(entry) = event {
        log::log!(entry.level, "{}", entry.message);
    }
}
pub fn write(level: Level, message: impl Into<String>) {
    if level > Level::Info && !verbose() {
        return;
    }
    emit(Event::Log(LogEntry {
        time: SystemTime::now(),
        level,
        message: message.into(),
    }));
}
pub fn verbose() -> bool {
    CONTEXT.with(|c| {
        c.borrow()
            .as_ref()
            .map_or_else(|| log::log_enabled!(Level::Debug), |c| c.verbose)
    })
}
pub fn cancelled() -> bool {
    CONTEXT.with(|c| {
        c.borrow()
            .as_ref()
            .is_some_and(|c| c.stop.load(Ordering::Acquire))
    })
}
pub fn check_cancelled() -> anyhow::Result<()> {
    anyhow::ensure!(!cancelled(), "Connection cancelled");
    Ok(())
}
