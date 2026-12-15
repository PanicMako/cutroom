//! Native window placement and project selection for the editor tabs.
use crate::{
    app::{Dialog, Studio},
    worker::EditTask,
};
use craft_adapter::{APPS, App, Intent};
use craft_host::{Editor, Launch, Pane, Phase};
use egui::{Context, Rect, Ui};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use ui_kit::{PERSONAS, action, heading, label};

pub struct Editors {
    pub tabs: HashMap<usize, Editor>,
    pub check: bool,
    pub origin: [i32; 2],
    pub focused: bool,
    pub minimized: bool,
    suspended: Arc<AtomicBool>,
    monitoring: bool,
    pub seek: Option<f64>,
    pub pending: Option<EditTask>,
    pub following: Option<String>,
    profiles: PathBuf,
}
impl Editors {
    pub fn new(check: bool) -> Self {
        let profiles = directories::ProjectDirs::from("", "", &project::BRAND.name)
            .map(|d| d.data_local_dir().join("editors"))
            .unwrap_or_else(|| std::env::temp_dir().join(&project::BRAND.name));
        Self {
            check,
            tabs: HashMap::new(),
            origin: [0; 2],
            focused: true,
            minimized: false,
            suspended: Arc::default(),
            monitoring: false,
            seek: None,
            pending: None,
            following: None,
            profiles,
        }
    }
    pub fn geometry(&mut self, frame: &eframe::Frame, ctx: &Context) {
        if let Some(window) = frame.winit_window() {
            if !self.monitoring && !self.tabs.is_empty() {
                self.monitoring = true;
                // A minimized native window can stop receiving all paint and
                // logic callbacks. Observe the shell without retaining it.
                let host = Arc::downgrade(window);
                let suspended = Arc::downgrade(&self.suspended);
                let wake = ctx.clone();
                std::thread::spawn(move || {
                    loop {
                        {
                            let (Some(host), Some(suspended)) =
                                (host.upgrade(), suspended.upgrade())
                            else {
                                break;
                            };
                            let hidden = host.is_minimized() == Some(true)
                                || host.is_visible() == Some(false);
                            if suspended.swap(hidden, Ordering::AcqRel) != hidden {
                                wake.request_repaint();
                            }
                        }
                        std::thread::sleep(Duration::from_millis(45));
                    }
                });
            }
            if let Ok(p) = window.inner_position() {
                self.origin = [p.x, p.y];
            }
            self.focused = window.has_focus();
            self.minimized = window.is_minimized() == Some(true)
                || window.is_visible() == Some(false)
                || ctx.input(|i| i.viewport().minimized == Some(true));
            if self.minimized {
                self.hide_except(0);
            }
        }
    }
    pub fn hide_except(&mut self, selected: usize) {
        for (&n, editor) in &mut self.tabs {
            if n != selected {
                editor.hide();
            }
        }
    }
    pub fn close_all(&mut self) {
        for editor in self.tabs.values() {
            editor.close();
        }
        for editor in self.tabs.values_mut() {
            editor.shutdown();
        }
        self.tabs.clear();
    }
    fn rect(&self, rect: Rect, scale: f32) -> Pane {
        let min = (rect.min.to_vec2() * scale).round();
        let max = (rect.max.to_vec2() * scale).round();
        Pane {
            position: [self.origin[0] + min.x as i32, self.origin[1] + min.y as i32],
            size: [
                (max.x - min.x).max(1.) as u32,
                (max.y - min.y).max(1.) as u32,
            ],
            visible: true,
            front: self.focused,
        }
    }
}
impl Studio {
    fn start_live_preview(&mut self) {
        let Some(mut task) = self.editors.pending.take() else {
            return;
        };
        if self.manager.stop.cancelled() {
            self.busy = None;
            self.status = "Stopped before opening the timeline.".into();
            return;
        }
        let editor = self
            .editors
            .tabs
            .get(&1)
            .filter(|e| e.launch.root == task.project.root && e.launch.document.is_none());
        if let Some(editor) = editor {
            let state = editor.status();
            if state.phase == Phase::Starting {
                self.editors.pending = Some(task);
                return;
            }
            if let Some(endpoint) = state.endpoint
                && let Some(plan) = task.plans.get(self.selected)
                && task.queue.watch(&plan.id, endpoint.clone()).is_ok()
            {
                task.editors.retain(|e| e.app != App::Video);
                task.editors.push(endpoint);
                self.editors.following = Some(plan.id.clone());
                self.bus.run(task);
                return;
            }
        } else if self.persona == 1
            && !self.approved
            && self.project.is_some()
            && !self.editors.tabs.contains_key(&1)
        {
            self.editors.pending = Some(task);
            return;
        }
        self.note("Live Video is unavailable. Rendering the approved previews in the background.");
        self.bus.run(task);
    }
    pub fn editor_input(&mut self, ctx: &Context) {
        self.start_live_preview();
        let shortcut = self.editors.tabs.values().find_map(Editor::take_shortcut);
        if let Some(i) = shortcut
            && let Some(&tab) = self.available.get(i)
        {
            self.switch(tab);
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }
    fn document(&self, app: App) -> Option<PathBuf> {
        let root = &self.project.as_ref()?.root;
        let plan = self.plans.get(self.selected)?;
        if !self.approved {
            return None;
        }
        let preview = self.report.is_none();
        let id = &plan.id;
        let path = match app {
            App::Video => format!(
                "craft/film/{id}{}.fcproj",
                if preview { "-preview" } else { "" }
            ),
            App::Motion => {
                let g = plan.beats.iter().flat_map(|b| &b.motion_graphics).next()?;
                let (w, h) = plan.target.aspect.dimensions(preview);
                format!("craft/motion/{id}/{w}x{h}/01-{:?}.ecproj", g.kind)
            }
            App::Sound if plan.music.is_some() => format!("craft/sound/{id}/mix.scraft"),
            App::Photo if !preview => "craft/photo/cover-1.psd".into(),
            _ => return None,
        };
        Some(root.join(path))
    }
    pub fn native_editor(&mut self, ui: &mut Ui) -> bool {
        let n = self.persona;
        let Some(p) = self.project.as_ref() else {
            return false;
        };
        let app = APPS[n - 1];
        let pane = self
            .editors
            .rect(ui.max_rect(), ui.ctx().pixels_per_point());
        let root = p.root.clone();
        let document = self.document(app);
        let profile = self
            .editors
            .profiles
            .join(
                uuid::Uuid::new_v5(
                    &uuid::Uuid::NAMESPACE_URL,
                    document
                        .as_ref()
                        .unwrap_or(&root)
                        .to_string_lossy()
                        .as_bytes(),
                )
                .to_string(),
            )
            .join(app.slug());
        let ctx = ui.ctx().clone();
        let mut restart = false;
        let existing = self.editors.tabs.get(&n);
        if existing.is_none_or(|e| {
            e.status().phase == Phase::Closed
                || e.launch.root != root
                || e.launch.document != document
        }) {
            let launch = Launch {
                app,
                binary: app.desktop(),
                root,
                profile,
                document,
                sequence: None,
                recovery: true,
                checking: self.editors.check,
                seek: if app == App::Video {
                    self.editors.seek.take()
                } else {
                    None
                },
            };
            let wake = ctx.clone();
            self.editors.tabs.insert(
                n,
                Editor::start_in_window(launch, pane, self.editors.suspended.clone(), move || {
                    wake.request_repaint()
                }),
            );
        }
        let editor = self.editors.tabs.get_mut(&n).unwrap();
        let state = editor.status();
        let mut pane = pane;
        pane.front |= state.window.is_some_and(|w| w.focus);
        if self.dialog.is_some() || self.editors.minimized {
            editor.hide();
        } else {
            editor.place(pane);
        }
        if state.phase == Phase::Ready
            && app == App::Video
            && let Some(s) = self.editors.seek.take()
            && let Some(ep) = state.endpoint
        {
            self.bus.do_work(
                "The timeline did not seek. Select the version again.",
                move |_| {
                    ep.session(Duration::from_secs(5))?
                        .execute(Intent::Seek(s))?;
                    Ok(())
                },
            );
        }
        let t = self.t;
        let name = PERSONAS[n];
        ui.add_space((ui.available_height() * 0.5 - 64.).max(0.));
        ui.vertical_centered(|ui| match state.phase {
            Phase::Starting | Phase::Closed => {
                ui.spinner();
                ui.label(heading(format!("Opening {name}"), 20., t.text));
                ui.label(label("Preparing the editor and its project.", 13., t.muted));
            }
            Phase::Missing => {
                ui.label(heading(
                    format!("Install {name} to edit this project"),
                    20.,
                    t.text,
                ));
                ui.label(label(
                    "Your rendered files and saved edits are still available.",
                    14.,
                    t.muted,
                ));
                if action(ui, t, "Open modules") {
                    self.dialog = Some(Dialog::Store);
                }
            }
            Phase::Failed => {
                ui.label(heading(format!("{name} stopped responding"), 21., t.text));
                ui.label(label(
                    "Restart the editor to reopen its last saved work.",
                    14.,
                    t.muted,
                ));
                restart = action(ui, t, "Restart");
            }
            Phase::Ready => {
                ui.label(heading(format!("{name} is open"), 18., t.muted));
            }
        });
        if restart {
            let mut launch = editor.launch.clone();
            launch.recovery = true;
            launch.sequence = state.sequence;
            self.editors.tabs.insert(
                n,
                Editor::start_in_window(launch, pane, self.editors.suspended.clone(), move || {
                    ctx.request_repaint()
                }),
            );
        }
        true
    }
}
