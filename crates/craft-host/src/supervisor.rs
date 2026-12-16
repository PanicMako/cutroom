//! One process supervisor per warm tab. The UI only sends geometry changes and
//! copies small snapshots. A blocked editor command cannot block window moves.
use crate::{Health, PING_PERIOD, Pane, Window, dock::Listener};
use anyhow::{Result, ensure};
use craft_adapter::{App, Endpoint, Intent};
use cutroom_pane::{Gpu, Importer, Input, Output, Texture};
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
    pub saved: Option<bool>,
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
            saved: None,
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

#[derive(Default)]
struct Frames {
    close_check: Option<Sender<bool>>,
    input: Input,
    output: Output,
    texture: Option<Texture>,
    id: u64,
}
struct Link {
    sheets: Arc<crate::dialog::Broker>,
    frames: Mutex<Frames>,
    gpu: Option<Gpu>,
}
impl Link {
    fn present(&self, texture: Texture, id: u64, mut output: Output) {
        let mut state = self.frames.lock().unwrap();
        state.texture = Some(texture);
        state.id = id;
        state.output.commands.append(&mut output.commands);
        state.output.clipboard.append(&mut output.clipboard);
        output.commands = std::mem::take(&mut state.output.commands);
        output.clipboard = std::mem::take(&mut state.output.clipboard);
        state.output = output;
    }
}
enum Request {
    Move(Pane),
    IdleLimit(Duration),
    Close,
    Crash,
}
pub struct Editor {
    pub launch: Launch,
    tx: Sender<Request>,
    link: Arc<Link>,
    state: Shared,
    last: Pane,
    idle_limit: Duration,
    worker: Option<JoinHandle<()>>,
}
impl Editor {
    pub fn start(launch: Launch, pane: Pane, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::start_in_window(launch, pane, Arc::default(), None, wake)
    }
    pub fn start_in_window(
        launch: Launch,
        pane: Pane,
        minimized: Arc<AtomicBool>,
        gpu: Option<Gpu>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let state = Shared::default();
        let shared = state.clone();
        let request = launch.clone();
        let link = Arc::new(Link {
            sheets: Arc::default(),
            frames: Mutex::new(Frames {
                input: Input {
                    scale: 1.,
                    focus: true,
                    ..Default::default()
                },
                ..Default::default()
            }),
            gpu,
        });
        let worker_link = link.clone();
        let (tx, rx) = mpsc::channel();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let worker = thread::spawn(move || {
            let result = supervise(
                &request,
                pane,
                &rx,
                &shared,
                &minimized,
                &worker_link,
                wake.clone(),
            );
            worker_link.sheets.stop();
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
            link,
            tx,
            state,
            last: pane,
            idle_limit: crate::idle_limit(),
            worker: Some(worker),
        }
    }
    /// Input and system output are consumed exactly once. The texture stays
    /// valid while another tab is active, including during a slow repaint.
    pub fn input(&self, input: Input) {
        self.link.frames.lock().unwrap().input.merge(input);
    }
    pub fn take_sheet(&self) -> Option<crate::Sheet> {
        self.link.sheets.take()
    }
    pub fn checking_files(&self) -> bool {
        self.link.sheets.waiting()
    }
    /// Ask the editor's own close handler. Never infer "saved" from a
    /// timeout, a missing control field or a background tab.
    pub fn ask_close(&self) -> Receiver<bool> {
        let (tx, rx) = mpsc::channel();
        let mut frames = self.link.frames.lock().unwrap();
        frames.close_check = Some(tx);
        frames.input.close_requested = true;
        rx
    }
    pub fn frame(&self) -> Option<(Texture, u64, Output)> {
        let mut state = self.link.frames.lock().unwrap();
        let texture = state.texture.clone()?;
        let output = Output {
            commands: std::mem::take(&mut state.output.commands),
            clipboard: std::mem::take(&mut state.output.clipboard),
            ..state.output.clone()
        };
        Some((texture, state.id, output))
    }
    pub fn has_frame(&self) -> bool {
        self.link.frames.lock().unwrap().texture.is_some()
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
        self.link.sheets.stop();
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
    saved: Option<bool>,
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
fn finish(child: &mut Child, dock: &mut crate::dock::Dock, link: &Link, pane: Pane) {
    let mut input = link.frames.lock().unwrap().input.take();
    input.exit = true;
    let _ = dock.exchange(pane.hidden(), input, &link.sheets);
    wait_for_flush(child);
}
fn wait_for_flush(child: &mut Child) {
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
            Ok(Request::Close) | Err(TryRecvError::Disconnected) => return Ok(true),
            Ok(Request::Crash) => anyhow::bail!("Test process killed."),
            Err(TryRecvError::Empty) => return Ok(false),
        }
    }
}
fn supports_panes(binary: &std::path::Path) -> Result<bool> {
    use std::io::Read;
    let mut file = std::fs::File::open(binary)?;
    let key = b"CUTROOM_SURFACE";
    let mut block = vec![0; 256 * 1024];
    let mut kept = 0;
    loop {
        let n = file.read(&mut block[kept..])?;
        if n == 0 {
            return Ok(false);
        }
        let end = kept + n;
        if memchr::memmem::find(&block[..end], key).is_some() {
            return Ok(true);
        }
        kept = (key.len() - 1).min(end);
        block.copy_within(end - kept..end, 0);
    }
}
fn supervise(
    request: &Launch,
    mut pane: Pane,
    rx: &Receiver<Request>,
    shared: &Shared,
    minimized: &AtomicBool,
    link: &Link,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Result<()> {
    let _lease = request.app.lease()?;
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port();
    let endpoint = Endpoint::new(request.app, port)?;
    std::fs::create_dir_all(&request.profile)?;
    if request.document.is_none() && request.root.file_name().is_some_and(|s| s == "untitled") {
        std::fs::create_dir_all(&request.root)?;
    }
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
    // Never run a legacy floating build. The integration ABI is a
    // constant of the signed binary, checked before process creation.
    ensure!(
        supports_panes(&binary)?,
        "Install the current editor for in-window editing."
    );
    let listener = Listener::prepare(&mut cmd)?;
    link.sheets
        .serve(&mut cmd, listener.nonce(), wake.clone())?;
    let inbox = listener.inbox()?;
    let gpu = match link.gpu.clone() {
        Some(gpu) => gpu,
        None => Gpu::offscreen()?,
    };
    let errors = if request.checking && std::env::var_os("CUTROOM_PROBE_DIAGNOSTICS").is_some() {
        Stdio::inherit()
    } else {
        Stdio::null()
    };
    let mut child = OwnedChild(
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors)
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
    dock.place(pane)?;
    let mut importer = Importer::new(gpu, inbox, child.0.id());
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
    let mut retiring = None;
    loop {
        if drain(rx, &mut pane, &mut idle)? {
            finish(&mut child.0, &mut dock, link, pane);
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
            Duration::from_millis(8)
        } else {
            Duration::from_millis(160)
        };
        if prior != Some(pane) || last_update.elapsed() >= interval || retiring.is_some() {
            let (mut input, close_check) = {
                let mut frames = link.frames.lock().unwrap();
                (frames.input.take(), frames.close_check.take())
            };
            // The snapshot alone cannot authorize a close. Recheck the
            // inactivity interval after draining this turn's visibility
            // changes, then let the editor veto a newly dirty document.
            let retire = retiring.take().is_some_and(|since| {
                Some(since) == idle.due() && close_check.is_none() && !link.sheets.waiting()
            });
            input.close_requested |= retire;
            let (window, reply) = dock.exchange(pane, input, &link.sheets)?;
            if reply.exiting {
                wait_for_flush(&mut child.0);
                return Ok(());
            }
            if retire {
                if reply.close_allowed == Some(true) && !link.sheets.waiting() {
                    finish(&mut child.0, &mut dock, link, pane);
                    return Ok(());
                }
                idle.since = Some(Instant::now());
            }
            let picture = reply.picture.is_some();
            if let Some(frame) = reply.picture {
                let local = importer.receive(frame)?;
                link.present(local, frame.id, reply.output.unwrap_or_default());
            }
            let current = (
                window.position,
                window.size,
                window.visible,
                window.decorated,
                window.focus,
            );
            let notify = geometry != Some(current)
                || window.shortcut != 0
                || (picture && pane.visible)
                || reply.close_allowed.is_some();
            {
                let mut state = shared.lock().unwrap();
                state.window = Some(window);
                if let (Some(check), Some(allowed)) = (close_check, reply.close_allowed) {
                    let _ = check.send(allowed);
                }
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
                    if answer.can_suspend && !link.sheets.waiting() {
                        retiring = answer.idle_since;
                    } else {
                        // Avoid polling a large project document on every ping.
                        idle.since = Some(Instant::now());
                    }
                }
                let mut state = shared.lock().unwrap();
                state.phase = Phase::Ready;
                if let Some(saved) = answer.saved {
                    state.saved = Some(saved);
                }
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
        if !checking && !link.sheets.waiting() && last_ping.elapsed() >= interval {
            let ep = endpoint.clone();
            let tx = probe_tx.clone();
            let idle_since = idle.due().filter(|_| ready);
            let watch_document = pane.visible && idle_since.is_none();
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
                            saved: watch_document.then(|| session.saved(&state)).flatten(),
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
        thread::sleep(Duration::from_millis(if pane.visible { 2 } else { 8 }));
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
    fn hide_then_restore_preserves_focus_and_cancels_any_inflight_retirement() -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let mut pane = Pane {
            position: [0, 0],
            size: [912, 520],
            visible: true,
            front: true,
        };
        let restored = pane;
        tx.send(Request::Move(restored.hidden()))?;
        let mut idle = Idle::default();
        assert!(!drain(&rx, &mut pane, &mut idle)?);
        assert_eq!(pane, restored.hidden());
        idle.update(pane.visible);
        assert!(idle.since.is_some());
        tx.send(Request::Move(restored))?;
        assert!(!drain(&rx, &mut pane, &mut idle)?);
        assert_eq!(pane, restored);
        assert!(pane.front && pane.visible && idle.since.is_none());
        Ok(())
    }
}
