//! Drive the real native event loop. Inputs go through the same egui events as
//! interactive use. The acceptance runner checks the resulting GPU readbacks.
use crate::{
    app::Studio,
    embed_check::{Check, Checks},
};
use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect, Shape, Ui};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

#[derive(Debug)]
struct DropPath(PathBuf);
impl egui::DroppedFile for DropPath {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Capture(&'static str),
    Click(&'static str),
    Type(&'static str),
    Plus,
    Shortcut(Key),
    Probe(Check),
    Resize,
    Size(u16, u16),
    Minimize,
    Move,
    Drop,
    Recording,
}
enum Input {
    Pointer(Pos2, bool),
    Text(&'static str),
    Key(Key, bool),
    Drop,
    Recording,
}

pub struct Smoke {
    dir: PathBuf,
    actions: VecDeque<Step>,
    checks: Checks,
    input: VecDeque<Input>,
    pending: Option<mpsc::Receiver<bool>>,
    settling: u8,
    shots: serde_json::Map<String, Value>,
    times: Vec<f64>,
    integration: Vec<f64>,
    was_indexing: bool,
    changed: Instant,
    done: bool,
    minimizing: Option<mpsc::Receiver<bool>>,
    minimized: bool,
}
impl Smoke {
    #[cfg(feature = "gpu-tests")]
    pub fn record_gpu_frame(&mut self, elapsed: Duration) {
        self.integration.push(elapsed.as_secs_f64() * 1000.);
    }

    pub fn new(dir: PathBuf) -> Self {
        use Step::*;
        let actions = VecDeque::from([
            Capture("welcome"),
            Click("Pro"),
            Capture("studio"),
            Shortcut(Key::Comma),
            Capture("appearance"),
            Click("Mint"),
            Click("Done"),
            Capture("mint"),
            Shortcut(Key::Comma),
            Click("Iris"),
            Click("Done"),
            Capture("iris"),
            Shortcut(Key::Comma),
            Click("Apricot"),
            Click("Done"),
            Capture("apricot"),
            Shortcut(Key::Comma),
            Click("Graphite"),
            Click("Done"),
            Capture("graphite"),
            Shortcut(Key::Comma),
            Click("Sky"),
            Click("Done"),
            Size(980, 660),
            Capture("compact"),
            Click("Animation"),
            Capture("compact-animation"),
            Size(1300, 820),
            Shortcut(Key::Num2),
            Capture("video"),
            Shortcut(Key::Num3),
            Capture("motion"),
            Shortcut(Key::Num4),
            Capture("photo"),
            Shortcut(Key::Num5),
            Capture("sound"),
            Shortcut(Key::Num6),
            Capture("vector"),
            Shortcut(Key::Num7),
            Capture("animation"),
            Shortcut(Key::Num1),
            Plus,
            Capture("modules"),
            Click("Manage"),
            Capture("manage"),
            Click("Agents"),
            Capture("agent-store"),
            Click("Done"),
            Click("Simple"),
            Shortcut(Key::L),
            Capture("light"),
            Shortcut(Key::L),
            Drop,
            Capture("footage"),
            Click("Continue to brief"),
            Capture("brief"),
            Click("Script"),
            Capture("script"),
            Click("Write one for me from the footage"),
            Capture("inferred"),
            Click("Cancel"),
            Click("Brand kit"),
            Capture("brand"),
            Click("Done"),
            Click("Style library"),
            Capture("styles"),
            Click("Done"),
            Click("Hook lab"),
            Capture("hooks"),
            Click("Preview hook"),
            Capture("hook-preview"),
            Click("Let Studio choose"),
            Click("Plan versions"),
            Capture("versions"),
            Click("Approve and preview"),
            Capture("review"),
            Click("At 0:01  ·  Try “faster here” or “use another take”"),
            Type("Faster here"),
            Click("Add comment"),
            Capture("commented"),
            Click("History"),
            Capture("history"),
            Click("Done"),
            Click("Undo"),
            Capture("undo"),
            Click("Redo"),
            Capture("redo"),
            Click("Mix and match"),
            Capture("mix"),
            Click("Apply mix"),
            Capture("mixed"),
            Click("Undo"),
            Click("Undo"),
            Capture("restored"),
            Click("Pick"),
            Click("Reject"),
            Capture("rated"),
            Click("Mute"),
            Click("Play"),
            Capture("playing"),
            Click("Pause"),
            Capture("paused"),
            Click("Choose export"),
            Capture("export"),
            Click("Export movies"),
            Capture("finished"),
            Click("Add narration"),
            Recording,
            Capture("voice"),
            Click("This is my voice and I consent to using it in this edition"),
            Capture("consent"),
            Recording,
            Capture("voice-reset"),
            Click("This is my voice and I consent to using it in this edition"),
            #[cfg(feature = "translations")]
            Click("Translate captions"),
            #[cfg(feature = "translations")]
            Click("Draft with agent"),
            #[cfg(feature = "translations")]
            Capture("draft"),
            Click("Export edition"),
            Capture("edition"),
            Click("Close"),
            Click("Save as template"),
            Click("Give it a name"),
            Type("Launch rhythm"),
            Capture("save-template"),
            Click("Save to library"),
            Click("Save series kit"),
            Click("Give it a name"),
            Type("Launch series"),
            Click("Save to library"),
            Click("Brief"),
            Click("My templates"),
            Capture("library"),
            Click("Launch series"),
            Click("Brand kit"),
            Capture("locked"),
            Click("Done"),
            Click("Restore previous brief"),
            Click("My templates"),
            Click("Launch rhythm"),
            Capture("reused"),
            Click("Restore previous brief"),
            Click("Pro"),
            Click("Review"),
            Plus,
            Click("Manage"),
            Click("Disable"),
            Click("Done"),
            Capture("disabled"),
            Click("Open in Video"),
            Capture("needs"),
            Click("Enable Video to edit the timeline"),
            Click("Done"),
            Capture("enabled"),
        ]);
        Self {
            dir,
            actions,
            checks: Checks::default(),
            input: VecDeque::new(),
            pending: None,
            settling: 4,
            shots: Default::default(),
            times: vec![],
            integration: vec![],
            was_indexing: false,
            changed: Instant::now(),
            done: false,
            minimizing: None,
            minimized: false,
        }
    }
    pub fn defaults(dir: PathBuf, reopen: bool) -> Self {
        use Step::*;
        let mut test = Self::new(dir);
        test.actions = if reopen {
            VecDeque::from([
                Capture("reopen"),
                Click("Keep viewing"),
                Click("Review"),
                Capture("playback"),
            ])
        } else {
            VecDeque::from([
                Capture("first-run"),
                Click("Done"),
                Click("Pro"),
                Capture("bundled"),
                Shortcut(Key::Num3),
                Capture("bundled-motion"),
                Shortcut(Key::Comma),
                Click("Iris"),
                Click("Light"),
                Click("Done"),
                Capture("saved-appearance"),
            ])
        };
        test
    }
    pub fn embed(dir: PathBuf) -> Self {
        use Check::*;
        use Step::*;
        let mut test = Self::new(dir);
        test.actions = VecDeque::from([
            Capture("project"),
            Click("Live"),
            Shortcut(Key::Num1),
            Click("Versions"),
            Capture("approved-plan"),
            Click("Approve and preview"),
            Probe(Open),
            Capture("host"),
            Move,
            Probe(Moved),
            Resize,
            Probe(Resized),
            Capture("resized"),
            Minimize,
            Capture("unminimized"),
            Shortcut(Key::Num1),
            Probe(Hidden),
            Click("Drop"),
            Capture("studio-return"),
            Shortcut(Key::Num2),
            Probe(Restored),
            Probe(Crash),
            Probe(Crashed),
            Capture("restart"),
            Click("Restart"),
            Probe(Recovered),
            Capture("recovered"),
            Click("Timeline"),
            Capture("documents"),
            Click("Keep editing"),
            Click("Find a take"),
            Type("morning"),
            Capture("transcript"),
        ]);
        test
    }
    pub fn input(&mut self, raw: &mut RawInput, isolated: bool) {
        // Production never enters this path. Let the scripted pointer own the
        // screenshot harness without swallowing native close/window events.
        // The separate embedding harness still exercises physical input.
        if isolated {
            raw.events.clear();
            raw.dropped_files.clear();
            raw.hovered_files.clear();
        }
        match self.input.pop_front() {
            Some(Input::Text(text)) => raw.events.push(Event::Text(text.into())),
            Some(Input::Pointer(pos, pressed)) => {
                raw.events.push(Event::PointerMoved(pos));
                raw.events.push(Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                });
            }
            Some(Input::Key(key, pressed)) => {
                let modifiers = Modifiers {
                    command: true,
                    ctrl: !cfg!(target_os = "macos"),
                    mac_cmd: cfg!(target_os = "macos"),
                    shift: key == Key::L,
                    ..Default::default()
                };
                raw.events.push(Event::ModifiersChanged(if pressed {
                    modifiers
                } else {
                    Modifiers::default()
                }));
                raw.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                });
            }
            Some(Input::Drop) => {
                let path = std::env::current_dir()
                    .unwrap()
                    .join("fixtures/launch-demo");
                raw.dropped_files.push(Arc::new(DropPath(path)));
            }
            Some(Input::Recording) => raw
                .dropped_files
                .push(Arc::new(DropPath(self.dir.join("synthetic-test.wav")))),
            None => (),
        }
    }
    fn finish(&mut self, ctx: &Context, studio: &Studio, failure: Option<String>) {
        self.done = true;
        let summary = json!({"error":failure,"project":studio.project.as_ref().map(|p|&p.root),"agent":studio.agent,
            "index_frames_ms":self.times,"integration_cpu_ms":self.integration,
            "first_frame_ms":studio.first_frame,"minimized":self.minimized,"shots":self.shots,"embedding":self.checks.results});
        if let Err(e) = project::save_json(&self.dir.join("smoke.json"), &summary) {
            eprintln!("Cannot write smoke report: {e}");
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    pub fn tick(
        &mut self,
        ui: &Ui,
        studio: &Studio,
        indexing: bool,
        duration: Duration,
        frame: &eframe::Frame,
    ) {
        if self.done {
            return;
        }
        if indexing {
            self.times.push(duration.as_secs_f64() * 1000.);
        }
        if self.was_indexing
            && let Some(cpu) = frame.info().cpu_usage
        {
            self.integration.push(cpu as f64 * 1000.);
        }
        self.was_indexing = indexing;
        if let Some(error) = &studio.error {
            self.finish(ui.ctx(), studio, Some(error.clone()));
            return;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(true) => self.pending = None,
                Err(mpsc::TryRecvError::Empty)
                    if self.changed.elapsed() < Duration::from_secs(20) =>
                {
                    return;
                }
                _ => return self.finish(ui.ctx(), studio, Some("Window capture failed".into())),
            }
        }
        if !self.input.is_empty() || studio.busy.is_some() || !studio.store.ready {
            return;
        }
        if self.settling > 0 {
            self.settling -= 1;
            return;
        }
        let Some(&next) = self.actions.front() else {
            self.finish(ui.ctx(), studio, None);
            return;
        };
        if self.changed.elapsed() > Duration::from_secs(180) {
            return self.finish(ui.ctx(), studio, Some(format!("Timed out before {next:?}")));
        }
        match next {
            Step::Probe(step) => {
                match self
                    .checks
                    .tick(step, &self.dir, studio, self.changed.elapsed())
                {
                    Ok(false) => return,
                    Err(e) => {
                        return self.finish(
                            ui.ctx(),
                            studio,
                            Some(format!("{step:?} check: {e:#}")),
                        );
                    }
                    Ok(true) => eprintln!("Video check {step:?} passed."),
                }
            }
            Step::Minimize => {
                if let Some(rx) = &self.minimizing {
                    match rx.try_recv() {
                        Ok(true) => {
                            self.minimizing = None;
                            self.minimized = true;
                        }
                        Err(mpsc::TryRecvError::Empty) => return,
                        _ => {
                            return self.finish(
                                ui.ctx(),
                                studio,
                                Some("The editor remained visible while minimized.".into()),
                            );
                        }
                    }
                } else if !self.minimized {
                    let Some(host) = frame.winit_window().cloned() else {
                        return;
                    };
                    let window = studio.editors.tabs[&1].window_monitor();
                    let (tx, rx) = mpsc::channel();
                    self.minimizing = Some(rx);
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        host.set_minimized(true);
                        let start = Instant::now();
                        let hidden = loop {
                            if host.is_minimized() == Some(true)
                                && window().is_some_and(|w| w.visible == Some(false))
                            {
                                break true;
                            }
                            if start.elapsed() > Duration::from_secs(6) {
                                break false;
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        };
                        host.set_minimized(false);
                        let _ = tx.send(hidden);
                        ctx.request_repaint();
                    });
                    return;
                }
                if !self.minimized
                    || studio.editors.minimized
                    || !studio.editors.tabs.get(&1).is_some_and(|e| {
                        e.pane().visible && e.status().window.is_some_and(|w| e.pane().matches(&w))
                    })
                {
                    if self.changed.elapsed() > Duration::from_secs(12) {
                        return self.finish(
                            ui.ctx(),
                            studio,
                            Some("The editor did not minimize and return with the shell.".into()),
                        );
                    }
                    return;
                }
                eprintln!("Video minimized and restored with the shell.");
            }
            Step::Size(w, h) => {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                        w as f32, h as f32,
                    )))
            }
            Step::Resize => ui
                .ctx()
                .send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1130., 744.))),
            Step::Move => {
                let pos = ui
                    .ctx()
                    .input(|i| i.viewport().outer_rect.map_or(egui::Pos2::ZERO, |r| r.min));
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::OuterPosition(
                        pos + egui::vec2(30., 17.),
                    ));
            }
            Step::Plus => {
                let Some(rect) = studio.store.plus else {
                    return self.finish(ui.ctx(), studio, Some("Missing module button".into()));
                };
                for pressed in [true, false] {
                    self.input.push_back(Input::Pointer(rect.center(), pressed));
                }
            }
            Step::Type(text) => self.input.push_back(Input::Text(text)),
            Step::Click(name) => {
                let Some((_, bounds)) = labels(ui).into_iter().find(|(text, _)| text == name)
                else {
                    return self.finish(ui.ctx(), studio, Some(format!("Missing button {name}")));
                };
                for pressed in [true, false] {
                    self.input
                        .push_back(Input::Pointer(bounds.center(), pressed));
                }
            }
            Step::Shortcut(key) => {
                if key == Key::Num2 {
                    self.checks.switch = Some(Instant::now());
                }
                for pressed in [true, false] {
                    self.input.push_back(Input::Key(key, pressed));
                }
            }
            Step::Drop => self.input.push_back(Input::Drop),
            Step::Recording => self.input.push_back(Input::Recording),
            Step::Capture(name) => {
                // A high refresh rate can fit several repaints inside egui's
                // fade-in. Wait for the actual painted window to settle.
                if self.changed.elapsed().as_secs_f32() < ui.style().animation_time + 0.08 {
                    return;
                }
                if name == "hook-preview"
                    && (studio.creative.preview.is_none()
                        || studio.creative.player.time < 0.5
                        || studio.creative.player.frames[0].is_none())
                {
                    return;
                }
                if name == "playing" && studio.player.time < 1.25 {
                    return;
                }
                if name == "transcript" && studio.matches.is_empty() {
                    return;
                }
                if matches!(
                    name,
                    "review"
                        | "playback"
                        | "commented"
                        | "undo"
                        | "redo"
                        | "mixed"
                        | "restored"
                        | "playing"
                        | "paused"
                ) && studio.player.frames.iter().any(Option::is_none)
                {
                    return;
                }
                let labels = labels(ui)
                    .into_iter()
                    .map(|(text, r)| json!({"text":text,"rect":[r.min.x,r.min.y,r.max.x,r.max.y]}))
                    .collect::<Vec<_>>();
                let coords = |r: Rect| [r.min.x, r.min.y, r.max.x, r.max.y];
                let toolbar = studio.toolbar.as_ref().map(|rail|json!({
                    "rect":coords(rail.bounds),"plus":coords(rail.plus),
                    "tools":rail.tools.iter().map(|&(n,r)| json!({"index":n,"rect":coords(r)})).collect::<Vec<_>>()
                }));
                self.shots.insert(name.into(),json!({
                    "toolbar":toolbar, "theme":studio.t.theme,
                    "edition":studio.narration.finished,
                    "voice_consent":studio.narration.request.recording.as_ref().is_some_and(|r|r.consent),
                    "can_render_voice":studio.plans.get(studio.selected).is_some_and(|plan|studio.narration.request.validate(plan).is_ok()),
                    "suggested":studio.creative.use_suggestion,"hooks":studio.creative.hooks.len(),
                    "hook_preview":studio.creative.preview.is_some(),"covers":studio.covers.len(),
                    "hook_playhead":studio.creative.player.time, "hook_playing":studio.creative.player.playing,
                    "draft":studio.revised_brief(), "can_export":studio.can_step(4),
                    "template":studio.brief.template.as_ref().map(|t| &t.name),
                    "series":studio.brief.series.as_ref().map(|s| &s.name),
                    "playhead":studio.player.time, "playing":studio.player.playing, "muted":studio.player.muted,
                    "progressive":studio.ready, "notes": studio.review.comments,
                    "edits": studio.review.revisions.first().map(|r|r.changes.len()),
                    "taste":[studio.taste.picks,studio.taste.rejections,studio.taste.comments],
                    "strategy":studio.plans.first().map(|p|p.strategy),
                    "labels":labels,"available":studio.available,"tab":studio.persona,"pro":studio.pro,"step":studio.step,"light":studio.t.light,
                    "media":studio.lib.media.len(),"missing":studio.lib.missing().map(|l|l.number).collect::<Vec<_>>(),
                    "plans":studio.plans.len(),"approved":studio.approved,"exported":studio.report.is_some(),
                    "scale":ui.ctx().pixels_per_point()
                }));
                eprintln!("Capturing {name}");
                let path = self.dir.join(format!("{name}.png"));
                let (tx, rx) = mpsc::channel();
                self.pending = Some(rx);
                let ctx = ui.ctx().clone();
                ui.ctx().request_screenshot(move |image| {
                    std::thread::spawn(move || {
                        let data: Vec<u8> =
                            image.pixels.iter().flat_map(|c| c.to_array()).collect();
                        let result = image::save_buffer(
                            path,
                            &data,
                            image.width() as u32,
                            image.height() as u32,
                            image::ColorType::Rgba8,
                        );
                        let _ = tx.send(result.is_ok());
                        ctx.request_repaint();
                    });
                });
            }
        }
        self.changed = Instant::now();
        self.actions.pop_front();
        self.settling = if studio.editors.check && matches!(next, Step::Shortcut(_)) {
            0
        } else {
            3
        };
    }
}

/// Read painted text, including hand-drawn button labels. Ignore clipped labels.
fn labels(ui: &Ui) -> Vec<(String, Rect)> {
    fn visit(shape: &Shape, clip: Rect, result: &mut Vec<(String, Rect)>) {
        match shape {
            Shape::Text(text) => {
                let rect = text.visual_bounding_rect().intersect(clip);
                if rect.is_positive() && text.fallback_color.a() > 0 {
                    result.push((text.galley.text().to_owned(), rect));
                }
            }
            Shape::Vec(group) => {
                for shape in group {
                    visit(shape, clip, result)
                }
            }
            _ => (),
        }
    }
    let mut ids = ui.ctx().memory(|m| m.layer_ids().collect::<Vec<_>>());
    if !ids.contains(&ui.layer_id()) {
        ids.push(ui.layer_id());
    }
    let screen = ui.ctx().content_rect();
    let mut results = vec![];
    ui.ctx().graphics(|g| {
        for id in ids {
            if let Some(list) = g.get(id) {
                for entry in list.all_entries() {
                    visit(
                        &entry.shape,
                        entry.clip_rect.intersect(screen),
                        &mut results,
                    );
                }
            }
        }
    });
    results
}
