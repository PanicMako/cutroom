//! Drive the real native event loop. Inputs go through the same egui events as
//! interactive use. The acceptance runner checks the resulting GPU readbacks.
use crate::app::Studio;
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
    Shortcut(Key),
    Drop,
}
enum Input {
    Pointer(Pos2, bool),
    Key(Key, bool),
    Drop,
}

pub struct Smoke {
    dir: PathBuf,
    actions: VecDeque<Step>,
    input: VecDeque<Input>,
    pending: Option<mpsc::Receiver<bool>>,
    settling: u8,
    shots: serde_json::Map<String, Value>,
    times: Vec<f64>,
    integration: Vec<f64>,
    was_indexing: bool,
    changed: Instant,
    done: bool,
}
impl Smoke {
    pub fn new(dir: PathBuf) -> Self {
        use Step::*;
        let actions = VecDeque::from([
            Capture("welcome"),
            Click("Pro"),
            Capture("studio"),
            Shortcut(Key::Num2),
            Capture("video"),
            Shortcut(Key::Num3),
            Capture("motion"),
            Shortcut(Key::Num4),
            Capture("photo"),
            Shortcut(Key::Num5),
            Capture("sound"),
            Shortcut(Key::Num1),
            Click("Simple"),
            Shortcut(Key::L),
            Capture("light"),
            Shortcut(Key::L),
            Drop,
            Capture("footage"),
            Click("Continue to brief"),
            Capture("brief"),
            Click("Plan versions"),
            Capture("versions"),
            Click("Approve and preview"),
            Capture("review"),
            Click("Choose export"),
            Capture("export"),
            Click("Export movies"),
            Capture("finished"),
        ]);
        Self {
            dir,
            actions,
            input: VecDeque::new(),
            pending: None,
            settling: 4,
            shots: Default::default(),
            times: vec![],
            integration: vec![],
            was_indexing: false,
            changed: Instant::now(),
            done: false,
        }
    }
    pub fn input(&mut self, raw: &mut RawInput) {
        match self.input.pop_front() {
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
            None => (),
        }
    }
    fn finish(&mut self, ctx: &Context, studio: &Studio, failure: Option<String>) {
        self.done = true;
        let summary = json!({"error":failure,"project":studio.project.as_ref().map(|p|&p.root),"agent":studio.agent,
            "index_frames_ms":self.times,"integration_cpu_ms":self.integration,
            "first_frame_ms":studio.first_frame,"shots":self.shots});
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
        previous_cpu: Option<f32>,
    ) {
        if self.done {
            return;
        }
        if indexing {
            self.times.push(duration.as_secs_f64() * 1000.);
        }
        if self.was_indexing
            && let Some(cpu) = previous_cpu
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
        if !self.input.is_empty() || studio.busy.is_some() {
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
                for pressed in [true, false] {
                    self.input.push_back(Input::Key(key, pressed));
                }
            }
            Step::Drop => self.input.push_back(Input::Drop),
            Step::Capture(name) => {
                if name == "review" && studio.player.frames.iter().any(Option::is_none) {
                    return;
                }
                let labels = labels(ui)
                    .into_iter()
                    .map(|(text, r)| json!({"text":text,"rect":[r.min.x,r.min.y,r.max.x,r.max.y]}))
                    .collect::<Vec<_>>();
                self.shots.insert(name.into(),json!({
                    "labels":labels,"tab":studio.persona,"pro":studio.pro,"step":studio.step,"light":studio.t.light,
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
        self.settling = 3;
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
