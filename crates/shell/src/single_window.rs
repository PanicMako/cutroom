//! A disposable native window exercise. The parent xtask audits OS windows
//! while this script holds each tab open. All clicks go through raw_input_hook.
use crate::app::Studio;
use anyhow::{Context, Result, ensure};
use craft_adapter::{APPS, Intent};
use craft_host::Phase;
use egui::{Pos2, Rect};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Audit {
    pub enabled: bool,
    pub owned_sheet: bool,
    pub before_reopen: Vec<u32>,
    pub before_ports: Vec<u16>,
    pub input: Vec<Value>,
    pub started: Option<Instant>,
    presentation: Option<mpsc::Receiver<f64>>,
    layout_ms: Option<f64>,
    texture_pixels: Option<[u32; 2]>,
    presented_ms: Option<f64>,
    number: usize,
    pending: Option<mpsc::Receiver<Result<Value>>>,
    sampling: bool,
}

impl Audit {
    #[cfg(target_os = "macos")]
    pub fn cancel_file_sheet(&mut self, frame: &eframe::Frame) -> Result<bool> {
        use objc2_app_kit::NSView;
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let RawWindowHandle::AppKit(host) = frame.window_handle()?.as_raw() else {
            anyhow::bail!("Expected the native Mac host.");
        };
        // SAFETY: called by the native test on AppKit's main thread, borrowing
        // this frame's live view. Only ever close this test window's own sheet.
        let view = unsafe { host.ns_view.cast::<NSView>().as_ref() };
        let window = view.window().context("Window not attached.")?;
        if let Some(sheet) = window.attachedSheet() {
            ensure!(
                sheet.sheetParent().is_some_and(|p| p == window),
                "Wrong sheet owner."
            );
            if !self.owned_sheet {
                self.owned_sheet = true;
                window.endSheet_returnCode(&sheet, 0);
                eprintln!("Video Open attached a sheet to Cutroom. Cancelled it.");
            }
            return Ok(false);
        }
        Ok(self.owned_sheet)
    }

    pub fn presented(&mut self, studio: &Studio, ctx: &egui::Context) {
        if let Some(started) = self.started
            && studio.full_editor()
            && studio
                .editors
                .compositor
                .presented(studio.persona)
                .is_some()
        {
            self.layout_ms = Some(started.elapsed().as_secs_f64() * 1000.);
            self.texture_pixels = studio.editors.compositor.texture_pixels();
            // End at a completed GPU framebuffer readback. CPU duration
            // through layout alone would miss the cost of the actual switch.
            let (tx, rx) = mpsc::channel();
            self.presentation = Some(rx);
            ctx.request_screenshot(move |_| {
                let _ = tx.send(started.elapsed().as_secs_f64() * 1000.);
            });
            self.started = None;
        }
    }
    pub fn sample(
        &mut self,
        dir: &Path,
        studio: &Studio,
        tab: usize,
        name: &str,
        elapsed: Duration,
    ) -> Result<bool> {
        ensure!(
            elapsed < Duration::from_secs(70),
            "Timed out waiting for {name}. Active tab {}, dialog {:?}, editor states {:?}.",
            studio.persona,
            studio.dialog,
            studio
                .editors
                .tabs
                .iter()
                .map(|(tab, editor)| {
                    let state = editor.status();
                    (
                        *tab,
                        state.phase,
                        state.checks,
                        state.saved,
                        editor.has_frame(),
                    )
                })
                .collect::<Vec<_>>()
        );
        if self.sampling {
            if dir.join(format!("observed-{}.json", self.number)).is_file() {
                self.number += 1;
                self.sampling = false;
                return Ok(true);
            }
            return Ok(false);
        }
        if studio.persona != tab || studio.project.is_none() {
            return Ok(false);
        }
        ensure!(
            studio.dialog.is_none(),
            "A clean editor blocked navigation: {:?}",
            studio.dialog
        );
        if let Some(rx) = &self.presentation {
            match rx.try_recv() {
                Ok(ms) => {
                    self.presented_ms = Some(ms);
                    self.presentation = None;
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(_) => anyhow::bail!("Frame completion lost."),
            }
        }
        let mut pids = Vec::new();
        let mut ports = Vec::new();
        let mut profiles = Vec::new();
        for n in 1..=APPS.len() {
            let Some(editor) = studio.editors.tabs.get(&n) else {
                return Ok(false);
            };
            let status = editor.status();
            ensure!(
                matches!(status.phase, Phase::Starting | Phase::Ready),
                "Workspace {n} failed to start ({:?}).",
                status.phase
            );
            let Some(window) = status.window else {
                return Ok(false);
            };
            if status.phase != Phase::Ready
                || !editor.pane().matches(&window)
                || editor.pane().visible != (n == tab)
                || !editor.has_frame()
            {
                return Ok(false);
            }
            if n == tab && studio.editors.compositor.presented(n).is_none() {
                return Ok(false);
            }
            pids.push(status.pid.context("Missing editor PID.")?);
            let endpoint = status.endpoint.context("Missing editor connection.")?;
            ensure!(
                endpoint.app == APPS[n - 1],
                "Connected to the wrong workspace."
            );
            ports.push(endpoint.port);
            profiles.push(&editor.launch.profile);
        }
        project::save_json(
            &dir.join(format!("stage-{}.json", self.number)),
            &json!({
                "name":name,"pids":pids,"ports":ports,"profiles":profiles,"tab":tab,"elapsed_ms":self.presented_ms.take(),
                "layout_ms":self.layout_ms.take(), "texture_pixels":self.texture_pixels.take()
            }),
        )?;
        self.sampling = true;
        Ok(false)
    }

    pub fn probe(
        &mut self,
        studio: &Studio,
        expected: &'static str,
        elapsed: Duration,
    ) -> Result<Option<Option<Pos2>>> {
        ensure!(
            elapsed < Duration::from_secs(25),
            "No response to {expected} input."
        );
        let editor = studio.editors.tabs.get(&1).context("Video has closed.")?;
        if let Some(rx) = &self.pending {
            let value = match rx.try_recv() {
                Ok(result) => result?,
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(_) => anyhow::bail!("The input probe disconnected."),
            };
            self.pending = None;
            let point = if let Some(rect) = value["razor"].as_array() {
                let r = studio
                    .editors
                    .compositor
                    .presented(1)
                    .context("Missing Video pane.")?;
                let xy = |i: usize| {
                    rect.get(i)
                        .and_then(Value::as_f64)
                        .map(|n| n as f32)
                        .context("Invalid tool rectangle.")
                };
                let point = r.min
                    + egui::vec2(xy(0)? + xy(2)? / 2., xy(1)? + xy(3)? / 2.)
                        * crate::compositor::fit(1, r.width());
                ensure!(r.contains(point), "The Razor tool is outside the pane.");
                Some(point)
            } else {
                None
            };
            self.input.push(value);
            return Ok(Some(point));
        }
        let endpoint = editor.status().endpoint.context("No Video connection.")?;
        let first = self.input.is_empty();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send((|| -> Result<Value> {
                let mut session = endpoint.session(Duration::from_secs(5))?;
                if first && !session.execute(Intent::UiInspect)?["activeSequence"].is_number() {
                    session.execute(Intent::Sequence {
                        name: "Pane input test",
                        width: 1280,
                        height: 720,
                        fps: 24.,
                    })?;
                }
                let start = Instant::now();
                loop {
                    let state = session.execute(Intent::UiInspect)?;
                    ensure!(
                        start.elapsed() < Duration::from_secs(14),
                        "Expected {expected}, found {}.",
                        state["ui"]["tool"]
                    );
                    if state["ui"]["tool"] == expected {
                        let mut proof = json!({"tool":expected,"size":state["window"]});
                        if !first {
                            return Ok(proof);
                        }
                        let tools = session.execute(Intent::Elements("tools."))?;
                        if let Some(tool) = tools.as_array().and_then(|a| {
                            a.iter()
                                .find(|w| w["id"] == "tools.Razor" && w["enabled"] == true)
                        }) {
                            proof["razor"] = tool["rect"].clone();
                            return Ok(proof);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(30));
                }
            })());
        });
        Ok(None)
    }
}
pub fn pixels(rect: Rect, scale: f32) -> [u32; 4] {
    [rect.min.x, rect.min.y, rect.max.x, rect.max.y].map(|n| (n * scale).round() as u32)
}
