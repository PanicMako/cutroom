//! Native window placement and project selection for the editor tabs.
use crate::{
    app::{Dialog, Studio},
    worker::{EditTask, Message},
};
use craft_adapter::{APPS, App, Intent};
use craft_host::{Editor, Launch, Pane, Phase};
use egui::{Context, Rect, Ui};
use render_farm::publish::{self, Selection};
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
    /// Only an explicit Full editor, Open in Video, or Live request can
    /// present a process. Normal persona changes remain inside the shell.
    pub full: Option<usize>,
    pub tabs: HashMap<usize, Editor>,
    pub next_project: Option<crate::worker::Import>,
    pub exit_confirmed: bool,
    pub check: bool,
    pub origin: [i32; 2],
    pub focused: bool,
    pub minimized: bool,
    pub idle_override: Option<Duration>,
    suspended: Arc<AtomicBool>,
    monitoring: bool,
    pub cover: usize,
    pub graphic: usize,
    pub seek: Option<f64>,
    pub pending: Option<EditTask>,
    pub following: Option<String>,
    profiles: PathBuf,
}
impl Editors {
    pub fn new(check: bool) -> Self {
        let profiles = craft_adapter::ModuleHome::standard().root.join("editors");
        Self {
            full: None,
            check,
            tabs: HashMap::new(),
            next_project: None,
            exit_confirmed: false,
            origin: [0; 2],
            focused: true,
            minimized: false,
            idle_override: craft_host::idle_override(),
            suspended: Arc::default(),
            monitoring: false,
            cover: 0,
            graphic: 0,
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
    pub fn full_editor(&self) -> bool {
        self.persona != 0 && self.editors.full == Some(self.persona) && self.project.is_some()
    }
    pub fn use_quick_tools(&mut self) {
        if self.persona == 1 {
            self.live = false;
            self.editors.seek = None;
        }
        self.editors.full = None;
        self.editors.hide_except(0);
    }
    pub fn has_session(&self, tab: usize) -> bool {
        self.editors
            .tabs
            .get(&tab)
            .is_some_and(|e| matches!(e.status().phase, Phase::Starting | Phase::Ready))
    }
    pub fn any_session(&self) -> bool {
        self.editors.tabs.keys().any(|&tab| self.has_session(tab))
    }
    pub(crate) fn resume_editor(&mut self, tab: usize) {
        self.editors.next_project = None;
        self.editors.full = Some(tab);
        self.editors.seek = None;
        self.switch(tab);
        self.player.suspend();
    }
    pub fn leave_editors_dialog(&mut self, ui: &mut Ui, quit: bool) {
        let t = self.t;
        ui.label(label(
            "Save your work in each open editor before continuing. Unsaved changes may be lost.",
            14.,
            t.text,
        ));
        ui.add_space(6.);
        for (tab, name) in PERSONAS.iter().enumerate().skip(1) {
            if self.has_session(tab) {
                ui.horizontal(|ui| {
                    ui.label(heading(*name, 14., t.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_kit::choice(ui, t, &format!("Resume {name}"), false) {
                            self.resume_editor(tab);
                        }
                    });
                });
            }
        }
        ui.add_space(8.);
        ui_kit::line(ui, t);
        ui.horizontal(|ui| {
            if ui_kit::ghost(ui, t, "Stay here") {
                self.dialog = None;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if quit {
                    if action(ui, t, "Close editors and quit") {
                        self.editors.exit_confirmed = true;
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                } else if action(ui, t, "Close and switch")
                    && let Some(request) = self.editors.next_project.take()
                {
                    self.begin_import(request);
                }
            });
        });
    }
    fn other_document(&self, tab: usize) -> bool {
        self.has_session(tab)
            && self.editors.tabs[&tab].launch.document != self.document(APPS[tab - 1])
    }
    fn close_editor(&mut self, tab: usize, replace: bool) {
        self.dialog = None;
        if self.editors.full == Some(tab) {
            self.use_quick_tools();
        }
        let Some(mut editor) = self.editors.tabs.remove(&tab) else {
            return;
        };
        editor.hide();
        self.start(
            crate::app::Busy::Editor,
            &format!("Closing the full {} editor", PERSONAS[tab]),
        );
        self.bus.do_work(
            "The editor could not close. Save your work and try again.",
            move |bus| {
                editor.shutdown();
                bus.send(Message::EditorClosed { tab, replace });
                Ok(())
            },
        );
    }
    pub fn end_editor_dialog(&mut self, ui: &mut Ui, tab: usize, replace: bool) {
        let t = self.t;
        let name = PERSONAS[tab];
        let message = if replace {
            format!(
                "{name} has another document open. Save it in the full editor before switching."
            )
        } else {
            format!("Save your work in {name} before closing it. You can continue in Quick tools.")
        };
        ui.label(label(message, 14., t.text));
        ui.label(label(
            "Unsaved edits in the full editor may be lost.",
            13.,
            t.warning,
        ));
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            if ui_kit::ghost(ui, t, "Resume editor") {
                self.resume_editor(tab);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action(
                    ui,
                    t,
                    if replace {
                        "Switch documents"
                    } else {
                        "Close editor"
                    },
                ) {
                    self.close_editor(tab, replace);
                }
            });
        });
    }
    pub fn open_editor(&mut self) {
        if self.project.is_none() || !self.check_editor_draft(self.persona) {
            self.live = false;
            return;
        }
        if self.other_document(self.persona) {
            self.dialog = Some(Dialog::EndEditor {
                tab: self.persona,
                replace: true,
            });
            return;
        }
        if self.persona == 1 && self.approved {
            self.editors.seek = Some(self.player.time);
        }
        self.editors.full = Some(self.persona);
        self.player.suspend();
    }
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
            && self.full_editor()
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
        // Once a clean session ends, revisiting its tab should land in
        // quick tools. Keep failed sessions available for explicit recovery.
        let mut left_full = false;
        self.editors.tabs.retain(|&tab, editor| {
            let closed = editor.status().phase == Phase::Closed;
            left_full |= closed && self.editors.full == Some(tab);
            !closed
        });
        if left_full {
            if self.editors.full == Some(1) {
                self.live = false;
                self.editors.seek = None;
            }
            self.editors.full = None;
        }
        self.start_live_preview();
        let shortcut = self.editors.tabs.values().find_map(Editor::take_shortcut);
        if self.dialog.is_none()
            && let Some(i) = shortcut
            && let Some(&tab) = self.available.get(i)
        {
            self.switch(tab);
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }
    pub fn update_session_visibility(&mut self) {
        let selected = if self.full_editor() { self.persona } else { 0 };
        let delay = self
            .editors
            .idle_override
            .unwrap_or_else(|| self.preferences.sessions.limit());
        for (&tab, editor) in &mut self.editors.tabs {
            // A modal can obscure the active document. Never count it as
            // abandoned and never retire an editor an agent is working in.
            editor.set_idle_limit(
                if selected == tab || self.busy.is_some() || self.dialog.is_some() {
                    Duration::MAX
                } else {
                    delay
                },
            );
            if selected != tab || self.dialog.is_some() {
                editor.hide();
            }
        }
    }
    fn selection(&self, app: App) -> Option<Selection> {
        if !self.approved || !self.store.required.contains(&app) {
            return None;
        }
        Some(match app {
            App::Video => Selection::Timeline,
            App::Photo if self.report.is_some() => Selection::Cover(self.editors.cover),
            App::Sound => Selection::Mix,
            App::Motion => {
                let count = self
                    .plans
                    .get(self.selected)?
                    .beats
                    .iter()
                    .map(|b| b.motion_graphics.len())
                    .sum::<usize>();
                Selection::Graphic(self.editors.graphic.min(count.saturating_sub(1)))
            }
            _ => return None,
        })
    }
    fn document(&self, app: App) -> Option<PathBuf> {
        if matches!(app, App::Vector | App::Animation) {
            return self.workspace.artwork.document(app);
        }
        if app == App::Photo
            && self.report.is_none()
            && self.workspace.covers.has_draft(self.editors.cover)
        {
            return Some(
                self.project
                    .as_ref()?
                    .root
                    .join(format!("craft/photo/draft-{}.psd", self.editors.cover + 1)),
            );
        }
        let path = self
            .selection(app)?
            .document(self.plans.get(self.selected)?, self.report.is_none())?;
        Some(self.project.as_ref()?.root.join(path))
    }
    pub fn editor_publication(&mut self, ui: &mut Ui) {
        if self.other_document(self.persona) {
            if ui_kit::ghost(ui, self.t, "Open selected document") && self.busy.is_none() {
                self.dialog = Some(Dialog::EndEditor {
                    tab: self.persona,
                    replace: true,
                });
            }
            return;
        }
        let Some(&app) = APPS.get(self.persona.wrapping_sub(1)) else {
            return;
        };
        let Some(action) = self.selection(app) else {
            return;
        };
        let Some(plan) = self.plans.get(self.selected) else {
            return;
        };
        let preview = self.report.is_none();
        if action.document(plan, preview).is_none() {
            return;
        }
        let t = self.t;
        let mut new_selection = None;
        if let Selection::Cover(i) | Selection::Graphic(i) = action {
            let n = if app == App::Photo {
                3
            } else {
                plan.beats.iter().map(|b| b.motion_graphics.len()).sum()
            };
            if n > 1 {
                if ui_kit::glyph(ui, t, ui_kit::Icon::Back, "Previous document") {
                    new_selection = Some((i + n - 1) % n);
                }
                ui.label(label(format!("{} / {n}", i + 1), 12., t.muted));
                if ui_kit::glyph(ui, t, ui_kit::Icon::Arrow, "Next document") {
                    new_selection = Some((i + 1) % n);
                }
            }
        }
        if let Some(index) = new_selection
            && self.busy.is_none()
        {
            self.dialog = Some(Dialog::ChangeDocument {
                tab: self.persona,
                index,
            });
            return;
        }
        let ready = self.editors.tabs.get(&self.persona).is_some_and(|e| {
            e.status().phase == Phase::Ready && e.launch.document == self.document(app)
        });
        let (name, tip) = match (action, preview) {
            (Selection::Timeline, true) => (
                "Render saved preview",
                "Save in Video first. Changes apply to this preview. Edit the master after export for final adjustments.",
            ),
            (Selection::Graphic(_), true) => (
                "Update preview",
                "Save in Motion first. This composition is linked to the preview resolution.",
            ),
            _ => (
                action.label(),
                "Save in the editor first. Update the linked export and keep a copy of the previous files.",
            ),
        };
        if ui
            .add_enabled_ui(ready && self.busy.is_none(), |ui| {
                ui_kit::button(
                    ui,
                    t,
                    name,
                    Some(ui_kit::Icon::Export),
                    ui_kit::Kind::Secondary,
                )
                .on_hover_text(tip)
                .clicked()
            })
            .inner
        {
            let Some(p) = self.project.clone() else {
                return;
            };
            let plan = plan.clone();
            let report = self.report.clone();
            self.start(crate::app::Busy::Export, "Publishing saved changes");
            let queue = self.queue.clone();
            self.bus.do_work("The saved changes could not be published. Save the document, check for offline media and retry.", move |bus| {
                publish::saved(&p, &plan, action, preview, &queue)?;
                if let Some(report) = report
                    && matches!(action, Selection::Cover(_))
                {
                    bus.send(Message::Covers(bus.covers(&p, &report)));
                }
                bus.send(Message::Published);
                Ok(())
            });
        }
    }
    pub fn documents_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        let tab = self.persona;
        let preview = self.report.is_none();
        let cut = self.plans.get(self.selected);
        let choices = match tab {
            1 | 4 => self
                .plans
                .iter()
                .enumerate()
                .filter(|(_, plan)| tab == 1 || Selection::Mix.document(plan, preview).is_some())
                .map(|(i, plan)| {
                    (
                        i,
                        format!(
                            "{}    {}    ·    {}",
                            plan.id.to_uppercase(),
                            plan.strategy.title(),
                            ui_kit::duration(plan.duration())
                        ),
                    )
                })
                .collect::<Vec<_>>(),
            2 => cut
                .into_iter()
                .flat_map(|p| &p.beats)
                .flat_map(|b| &b.motion_graphics)
                .enumerate()
                .map(|(i, g)| {
                    (
                        i,
                        format!(
                            "{:02}    {}",
                            i + 1,
                            g.text.chars().take(46).collect::<String>()
                        ),
                    )
                })
                .collect(),
            3 => (0..3).map(|i| (i, format!("Cover {}", i + 1))).collect(),
            _ => Vec::new(),
        };
        let selected = match tab {
            3 => self.editors.cover,
            2 => self.editors.graphic.min(choices.len().saturating_sub(1)),
            _ => self.selected,
        };
        let Some(&app) = tab.checked_sub(1).and_then(|i| APPS.get(i)) else {
            self.dialog = None;
            return;
        };
        if choices.is_empty() || !self.store.required.contains(&app) {
            ui.label(label("This cut has no saved document here. Choose another version or create one in the editor.",14.,t.muted));
        } else {
            ui.label(label(if preview {
                "These are preview projects. Export your cuts to open the full-resolution documents."
            } else {
                "Save changes in the editor, then update the linked export from the toolbar."
            },13.,t.muted));
            for (i, title) in choices {
                ui.horizontal(|ui| {
                    if tab == 3
                        && let Some(tex) = self.covers.get(i)
                    {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(132., 74.), egui::Sense::hover());
                        ui_kit::image(ui, tex, rect, 12);
                    }
                    if ui_kit::choice(ui, t, &title, i == selected) {
                        self.dialog =
                            (i != selected).then_some(Dialog::ChangeDocument { tab, index: i });
                    }
                });
            }
        }
        if ui_kit::ghost(ui, t, "Keep editing") {
            self.dialog = None;
        }
    }
    pub fn sound_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(label(
            "Lower the soundtrack while someone is speaking. The music rises between lines.",
            14.,
            t.muted,
        ));
        ui.checkbox(&mut self.brief.auto_duck, "Lower music under speech");
        if self.revised_brief() {
            ui.label(label("Replan in Studio to preview the new mix. The current export stays available until you render again.",13.,t.strong));
            if action(ui, t, "Review brief") {
                self.switch(0);
                self.step = 1;
            }
        } else if action(ui, t, "Done") {
            self.dialog = None;
        }
    }
    pub fn check_levels(&mut self) {
        let (Some(p), Some(plan)) = (self.project.clone(), self.plans.get(self.selected)) else {
            return;
        };
        let target = plan.target.loudness_lufs;
        let id = plan.id.clone();
        let kind = if self.report.is_some() {
            "final"
        } else {
            "previews"
        };
        self.start(crate::app::Busy::Style, "Measuring the rendered mix");
        self.bus.do_work("The mix could not be measured. Render the preview or export again.", move |bus| {
            let path=p.scoped(std::path::Path::new(&format!("renders/{kind}/{id}.mp4")))?;
            let probe=media_brain::probe(&path)?;
            let mix=media_brain::analyze_audio(&path,probe.channels)?;
            let text=if let Some(lufs)=mix.lufs {
                let peak=20.*mix.peak.max(1e-6).log10();
                format!("{}  ·  {lufs:.1} LUFS integrated  ·  target {target:.0} LUFS  ·  {peak:.1} dBFS sample peak",id.to_uppercase())
            } else {
                "The rendered mix is silent. Check your tracks and update the mix.".to_string()
            };
            bus.send(Message::Levels(text));
            Ok(())
        });
    }
    pub fn change_document_dialog(&mut self, ui: &mut Ui, tab: usize, index: usize) {
        let t = self.t;
        ui.label(label(
            format!(
                "This will close the current document and open {} {}.",
                match tab {
                    1 => "timeline",
                    2 => "graphic",
                    3 => "cover",
                    _ => "mix",
                },
                index + 1
            ),
            14.,
            t.text,
        ));
        ui.label(label(
            "Save your changes in the editor before switching. Unsaved changes may be lost.",
            13.,
            t.muted,
        ));
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if ui_kit::ghost(ui, t, "Stay here") {
                self.dialog = None;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action(ui, t, "Switch documents") && self.persona == tab {
                    match tab {
                        3 => self.editors.cover = index,
                        2 => self.editors.graphic = index,
                        _ if index < self.plans.len() => {
                            self.selected = index;
                            self.player.reset();
                            self.editors.graphic = 0;
                        }
                        _ => {}
                    }
                    self.close_editor(tab, true);
                }
            });
        });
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
        // Changing the cut in Studio must never replace a hidden editor's
        // document. Keep that session until the user confirms a switch.
        let other = self.other_document(n);
        if existing.is_none() {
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
            && !other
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
        let mut leave = false;
        let mut raise = false;
        ui.add_space((ui.available_height() * 0.5 - 84.).max(0.));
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
                // The OS may put the dock behind the host while switching
                // Spaces. Leave recovery controls under the auxiliary window.
                ui.label(heading(format!("{name}  ·  Full editor"), 20., t.text));
                ui.label(label(
                    "If the editor is hidden, bring it back into this pane.",
                    13.,
                    t.muted,
                ));
                ui.add_space(8.);
                raise = action(ui, t, "Bring editor forward");
                leave = ui_kit::ghost(ui, t, "Return to quick tools");
            }
        });
        if raise {
            editor.raise();
        }
        if leave {
            self.use_quick_tools();
            return true;
        }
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
