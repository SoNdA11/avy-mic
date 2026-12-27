//! Receive session running on its own thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use avy_mic_host::{
    HostError, LiveHandle, ReceiveConfig, ReceiveInfo, ReceiveSession, SessionSnapshot,
};

use crate::error::DesktopError;

const POLL_INTERVAL: Duration = Duration::from_millis(4);
const PUBLISH_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Shared {
    snapshot: Option<(SessionSnapshot, Duration)>,
    error: Option<String>,
}

/// Handle to a running session; dropping it stops the session and removes the
/// virtual microphone.
pub(crate) struct SessionThread {
    info: ReceiveInfo,
    live: LiveHandle,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SessionThread {
    pub(crate) fn start(config: ReceiveConfig) -> Result<Self, DesktopError> {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("avy-mic-session".to_owned())
            .spawn({
                let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
                move || run(config, &ready, &shared, &stop)
            })?;
        // The audio streams must be created on the thread that owns them.
        let (info, live) = match started.recv() {
            Ok(result) => result?,
            Err(_) => return Err(DesktopError::SessionThread),
        };
        Ok(Self {
            info,
            live,
            shared,
            stop,
            thread: Some(thread),
        })
    }

    pub(crate) fn info(&self) -> &ReceiveInfo {
        &self.info
    }

    pub(crate) fn live(&self) -> &LiveHandle {
        &self.live
    }

    pub(crate) fn snapshot(&self) -> Option<(SessionSnapshot, Duration)> {
        self.shared.lock().ok()?.snapshot
    }

    /// Error that ended the session, if any.
    pub(crate) fn error(&self) -> Option<String> {
        match self.shared.lock() {
            Ok(shared) => shared.error.clone(),
            Err(_) => Some(DesktopError::SessionThread.to_string()),
        }
    }
}

impl Drop for SessionThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

type Started = Result<(ReceiveInfo, LiveHandle), HostError>;

fn run(
    config: ReceiveConfig,
    ready: &mpsc::SyncSender<Started>,
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
) {
    let mut session = match ReceiveSession::start(config) {
        Ok(session) => session,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok((session.info().clone(), session.live())));

    let started = Instant::now();
    let mut published = None::<Instant>;
    while !stop.load(Ordering::Acquire) {
        let result = session.step(POLL_INTERVAL);
        if result.is_ok() && published.is_some_and(|at| at.elapsed() < PUBLISH_INTERVAL) {
            continue;
        }
        published = Some(Instant::now());
        if let Ok(mut shared) = shared.lock() {
            shared.snapshot = Some((session.snapshot(), started.elapsed()));
            shared.error = result.as_ref().err().map(ToString::to_string);
        }
        if result.is_err() {
            break;
        }
    }
}
