//! One process supervisor per warm tab. The UI only sends geometry changes and
//! copies small snapshots. A blocked editor command cannot block window moves.
use crate::{Health, PING_PERIOD, Pane, Window, dock::Listener};
use anyhow::{Result, ensure};
use craft_adapter::{App, Endpoint, Intent};
use std::{
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    process::{Child, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
#[derive(Debug, Clone)]
pub struct Launch {
    pub app: App,
    pub binary: PathBuf,
    pub root: PathBuf,
    pub profile: PathBuf,
    pub document: Option<PathBuf>,
    pub recovery: bool,
    pub checking: bool,
    pub seek: Option<f64>,
    pub sequence: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Starting,
    Ready,
    Failed,
    Missing,
    Closed,
}
#[derive(Clone)]
pub struct Snapshot {
    pub phase: Phase,
    pub pid: Option<u32>,
    pub endpoint: Option<Endpoint>,
    pub window: Option<Window>,
    pub checks: usize,
    pub sequence: Option<u64>,
    pub shortcut: Option<usize>,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            phase: Phase::Starting,
            pid: None,
            endpoint: None,
            window: None,
            checks: 0,
            sequence: None,
            shortcut: None,
        }
    }
}
type Shared = Arc<Mutex<Snapshot>>;
enum Request {
    Move(Pane),
    IdleLimit(Duration),
    Lower,
    Close,
    Crash,
}
pub struct Editor {
    pub launch: Launch,
    tx: Sender<Request>,
    state: Shared,
    last: Pane,
    idle_limit: Duration,
    worker: Option<JoinHandle<()>>,
}
impl Editor {
    pub fn start(launch: Launch, pane: Pane, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::start_in_window(launch, pane, Arc::default(), wake)
    }
    pub fn start_in_window(
        launch: Launch,
        pane: Pane,
        minimized: Arc<AtomicBool>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let state = Shared::default();
        let shared = state.clone();
        let request = launch.clone();
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let result = supervise(&request, pane, &rx, &shared, &minimized, &wake);
            if request.checking
                && let Err(e) = &result
            {
                eprintln!("Editor probe ended: {e:#}");
            }
            let phase = match result {
                Ok(()) => Phase::Closed,
                Err(_) if !request.binary.is_file() => Phase::Missing,
                Err(_) => Phase::Failed,
            };
            {
                let mut state = shared.lock().unwrap();
                state.phase = phase;
                state.endpoint = None;
                state.pid = None;
                state.window = None;
            }
            wake();
        });
        Self {
            launch,
            tx,
            state,
            last: pane,
            idle_limit: crate::idle_limit(),
            worker: Some(worker),
        }
    }
    pub fn status(&self) -> Snapshot {
        self.state.lock().unwrap().clone()
    }
    pub fn window_monitor(&self) -> impl Fn() -> Option<Window> + Send + 'static {
        let state = self.state.clone();
        move || state.lock().unwrap().window
    }
    pub fn take_shortcut(&self) -> Option<usize> {
        self.state.lock().unwrap().shortcut.take()
    }
    pub fn place(&mut self, pane: Pane) {
        if pane != self.last {
            self.last = pane;
            let _ = self.tx.send(Request::Move(pane));
        }
    }
    pub fn pane(&self) -> Pane {
        self.last
    }
    pub fn hide(&mut self) {
        self.place(self.last.hidden())
    }
    /// A preference change also applies to an already hidden editor. During
    /// an edit or a modal interaction the shell can pause the timer with MAX.
    pub fn set_idle_limit(&mut self, limit: Duration) {
        if self.idle_limit != limit {
            self.idle_limit = limit;
            let _ = self.tx.send(Request::IdleLimit(limit));
        }
    }
    /// Re-order a dock obscured by a Space or window-manager transition.
    /// The supervisor acknowledges the hidden state before restoring it.
    pub fn raise(&mut self) {
        if self.last.visible {
            self.last.front = true;
            let _ = self.tx.send(Request::Lower);
            let _ = self.tx.send(Request::Move(self.last));
        }
    }
    /// Crash injection is available only for the ephemeral test project.
    pub fn crash_check(&self) -> Result<()> {
        ensure!(
            self.launch.checking,
            "Crash checks require a private test session."
        );
        self.tx
            .send(Request::Crash)
            .map_err(|_| anyhow::anyhow!("Editor already closed."))
    }
    pub fn close(&self) {
        let _ = self.tx.send(Request::Close);
    }
    /// Only wait in a background worker or during application shutdown.
    pub fn shutdown(&mut self) {
        self.close();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Drop for Editor {
    fn drop(&mut self) {
        self.close();
    }
}
struct OwnedChild(Child);
struct Probe {
    sequence: Option<u64>,
    // Pair the answer with this exact interval of inactivity. A switch back
    // to the tab must invalidate an outstanding decision to close it.
    idle_since: Option<Instant>,
    can_suspend: bool,
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}
fn finish(child: &mut Child, endpoint: &Endpoint) {
    // Request a normal shutdown so the editor can flush recovery data.
    if let Ok(mut ui) = endpoint.session(Duration::from_millis(700)) {
        let _ = ui.execute(Intent::Quit);
    }
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
}
struct Idle {
    limit: Duration,
    since: Option<Instant>,
}
impl Default for Idle {
    fn default() -> Self {
        Self {
            limit: crate::idle_limit(),
            since: None,
        }
    }
}
impl Idle {
    fn update(&mut self, visible: bool) {
        if visible || self.limit == Duration::MAX {
            self.since = None;
        } else {
            self.since.get_or_insert_with(Instant::now);
        }
    }
    fn due(&self) -> Option<Instant> {
        self.since.filter(|since| since.elapsed() >= self.limit)
    }
}
fn drain(rx: &Receiver<Request>, pane: &mut Pane, idle: &mut Idle) -> Result<bool> {
    loop {
        match rx.try_recv() {
            Ok(Request::Move(p)) => {
                // Even if multiple moves are coalesced, showing the window
                // invalidates a pending clean-document probe.
                if p.visible {
                    idle.since = None;
                }
                *pane = p;
            }
            Ok(Request::IdleLimit(limit)) => {
                idle.limit = limit;
                idle.since = None;
            }
            Ok(Request::Lower) => {
                *pane = pane.hidden();
                return Ok(false);
            }
            Ok(Request::Close) | Err(TryRecvError::Disconnected) => return Ok(true),
            Ok(Request::Crash) => anyhow::bail!("Test process killed."),
            Err(TryRecvError::Empty) => return Ok(false),
        }
    }
}
fn supervise(
    request: &Launch,
    mut pane: Pane,
    rx: &Receiver<Request>,
    shared: &Shared,
    minimized: &AtomicBool,
    wake: &(impl Fn() + Sync),
) -> Result<()> {
    let _lease = request.app.lease()?;
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port();
    let endpoint = Endpoint::new(request.app, port)?;
    std::fs::create_dir_all(&request.profile)?;
    let root = request.root.canonicalize()?;
    let binary = request.binary.canonicalize()?;
    if let Some(doc) = request.document.as_ref() {
        ensure!(
            doc.canonicalize()?.starts_with(&root),
            "Choose an editor file in this project."
        );
    }
    let mut cmd = endpoint.editor(
        &binary,
        &root,
        &request.profile,
        request.document.as_deref(),
        request.recovery,
        request.checking && !request.recovery,
    );
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some() {
        cmd.env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET");
    }
    let listener = Listener::prepare(&mut cmd)?;
    let mut child = OwnedChild(
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    shared.lock().unwrap().pid = Some(child.0.id());
    wake();
    let started = Instant::now();
    let mut idle = Idle::default();
    let mut dock = loop {
        if drain(rx, &mut pane, &mut idle)? {
            return Ok(());
        }
        ensure!(
            started.elapsed() < Duration::from_secs(45) && child.0.try_wait()?.is_none(),
            "The editor could not open its window."
        );
        if let Some(dock) = listener.accept()? {
            break dock;
        }
        thread::sleep(Duration::from_millis(12));
    };
    drop(listener);
    let (probe_tx, probe_rx) = mpsc::channel::<Option<Probe>>();
    let mut health = Health::default();
    let mut checking = false;
    let mut ready = false;
    let mut last_ping = Instant::now() - PING_PERIOD;
    let mut last_update = Instant::now() - PING_PERIOD;
    let mut prior = None;
    let mut geometry = None;
    let mut seek = request.seek;
    let mut restore = request.sequence;
    loop {
        if drain(rx, &mut pane, &mut idle)? {
            let _ = dock.place(pane.hidden());
            finish(&mut child.0, &endpoint);
            return Ok(());
        }
        if let Some(exit) = child.0.try_wait()? {
            ensure!(exit.success(), "The editor exited unexpectedly.");
            return Ok(());
        }
        let pane = if minimized.load(Ordering::Acquire) {
            pane.hidden()
        } else {
            pane
        };
        idle.update(pane.visible);
        // A hidden warm editor needs no continuously rendered frames.
        let interval = if pane.visible {
            Duration::from_millis(40)
        } else {
            Duration::from_millis(600)
        };
        if prior != Some(pane) || last_update.elapsed() >= interval {
            let window = dock.place(pane)?;
            let current = (
                window.position,
                window.size,
                window.visible,
                window.decorated,
                window.focus,
            );
            let notify = geometry != Some(current) || window.shortcut != 0;
            {
                let mut state = shared.lock().unwrap();
                state.window = Some(window);
                if (1..=9).contains(&window.shortcut) {
                    state.shortcut = Some(window.shortcut as usize - 1);
                }
            }
            if notify {
                wake();
            }
            geometry = Some(current);
            prior = Some(pane);
            last_update = Instant::now();
        }
        if let Ok(probe) = probe_rx.try_recv() {
            checking = false;
            health.ping(probe.is_some());
            if let Some(answer) = probe {
                if answer.idle_since.is_some() && answer.idle_since == idle.due() {
                    if answer.can_suspend {
                        finish(&mut child.0, &endpoint);
                        return Ok(());
                    }
                    // Avoid polling a large project document on every ping.
                    idle.since = Some(Instant::now());
                }
                let mut state = shared.lock().unwrap();
                state.phase = Phase::Ready;
                state.endpoint = Some(endpoint.clone());
                state.checks += 1;
                state.sequence = answer.sequence;
                restore = None;
                drop(state);
                seek = None;
                ready = true;
                wake();
            }
            if ready {
                ensure!(
                    !health.needs_restart(),
                    "The editor missed three health checks."
                )
            }
        }
        ensure!(
            ready || started.elapsed() < Duration::from_secs(45),
            "The control channel did not start."
        );
        let interval = if ready {
            PING_PERIOD
        } else {
            Duration::from_millis(200)
        };
        if !checking && last_ping.elapsed() >= interval {
            let ep = endpoint.clone();
            let tx = probe_tx.clone();
            let idle_since = idle.due().filter(|_| ready);
            thread::spawn(move || {
                let result = ep
                    .session(Duration::from_millis(1500))
                    .and_then(|mut session| {
                        let mut state = session.execute(Intent::UiInspect)?;
                        // The recovery file retains the entire project. FilmCraft
                        // opens its first sequence by default after recovery.
                        if let Some(id) = restore
                            && state["activeSequence"] != id
                            && session.execute(Intent::ActivateSequence(id)).is_ok()
                        {
                            state = session.execute(Intent::UiInspect)?;
                        }
                        ensure!(state.is_object(), "Missing editor state.");
                        if let Some(s) = seek {
                            session.execute(Intent::Seek(s))?;
                        }
                        Ok(Probe {
                            sequence: state["activeSequence"].as_u64(),
                            idle_since,
                            can_suspend: idle_since.is_some() && session.can_suspend(&state),
                        })
                    });
                let _ = tx.send(result.ok());
            });
            last_ping = Instant::now();
            checking = true;
        }
        thread::sleep(Duration::from_millis(if pane.visible { 5 } else { 12 }));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn showing_a_tab_or_changing_the_delay_invalidates_a_close_in_flight() -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let mut pane = Pane {
            position: [0, 0],
            size: [960, 660],
            visible: false,
            front: false,
        };
        let mut idle = Idle {
            limit: Duration::from_secs(10),
            since: None,
        };
        idle.update(false);
        assert!(idle.due().is_none());
        let stale = Instant::now() - Duration::from_secs(11);
        idle.since = Some(stale);
        assert_eq!(idle.due(), Some(stale));
        tx.send(Request::Move(Pane {
            visible: true,
            ..pane
        }))?;
        tx.send(Request::Move(pane))?;
        assert!(!drain(&rx, &mut pane, &mut idle)?);
        idle.update(pane.visible);
        assert!(idle.due().is_none() && idle.since != Some(stale));
        idle.since = Some(stale);
        tx.send(Request::IdleLimit(Duration::MAX))?;
        assert!(!drain(&rx, &mut pane, &mut idle)?);
        idle.update(pane.visible);
        assert_eq!(idle.since, None);
        tx.send(Request::IdleLimit(Duration::ZERO))?;
        assert!(!drain(&rx, &mut pane, &mut idle)?);
        idle.update(pane.visible);
        assert!(idle.due().is_some() && idle.due() != Some(stale));
        idle.update(true);
        assert!(idle.due().is_none());
        Ok(())
    }
    #[test]
    fn stale_moves_coalesce_and_close_wins() -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let mut pane = Pane {
            position: [0, 0],
            size: [300, 400],
            visible: true,
            front: true,
        };
        for w in 301..500 {
            tx.send(Request::Move(Pane {
                size: [w, 400],
                ..pane
            }))
            .unwrap();
        }
        let mut idle = Idle::default();
        assert!(!drain(&rx, &mut pane, &mut idle)?);
        assert_eq!(pane.size, [499, 400]);
        tx.send(Request::Close).unwrap();
        assert!(drain(&rx, &mut pane, &mut idle)?);
        Ok(())
    }
    #[test]
    fn forced_reorder_does_not_coalesce_with_the_next_move() -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let mut pane = Pane {
            position: [0, 0],
            size: [912, 520],
            visible: true,
            front: true,
        };
        let restored = pane;
        tx.send(Request::Lower)?;
        tx.send(Request::Move(restored))?;
        let mut idle = Idle::default();
        assert!(!drain(&rx, &mut pane, &mut idle)?);
        assert_eq!(pane, restored.hidden());
        assert!(!drain(&rx, &mut pane, &mut idle)?);
        assert_eq!(pane, restored);
        Ok(())
    }
}
