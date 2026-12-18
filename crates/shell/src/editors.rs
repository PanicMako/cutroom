//! Embedded GPU surfaces and project selection for the editor tabs.
use crate::{
    app::{Dialog, Studio},
    worker::{EditTask, Message},
};
use craft_adapter::{APPS, App, Intent};
use craft_host::{Editor, Launch, Pane, Phase};
use egui::{Context, Rect, Ui};
use render_farm::publish::{self, Selection};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use ui_kit::{PERSONAS, action, heading, label};

/// Keep the cold start and inactive panes at their eventual content size.
/// During live window drags, only the foreground editor follows every frame.
#[derive(Default)]
struct DeferredLayout {
    current: Option<(Rect, f32, crate::panels::Docks)>,
    changed: Option<Instant>,
}

#[derive(Debug, PartialEq)]
enum LayoutChange {
    Stable,
    Wait(Duration),
    Resize,
}

impl DeferredLayout {
    const DELAY: Duration = Duration::from_millis(180);

    fn update(
        &mut self,
        viewport: Rect,
        scale: f32,
        docks: crate::panels::Docks,
        now: Instant,
    ) -> LayoutChange {
        let next = (viewport, scale, docks);
        if self.current != Some(next) {
            if self.current.is_some() {
                self.changed = Some(now);
            }
            self.current = Some(next);
        }
        let Some(changed) = self.changed else {
            return LayoutChange::Stable;
        };
        let wait = Self::DELAY.saturating_sub(now.duration_since(changed));
        if !wait.is_zero() {
            return LayoutChange::Wait(wait);
        }
        self.changed = None;
        LayoutChange::Resize
    }
}

fn pane_input(tab: usize, pane: Pane, scale: f32) -> craft_host::Input {
    craft_host::Input {
        focus: pane.visible,
        scale: scale * crate::compositor::fit(tab, pane.size[0] as f32 / scale),
        ..Default::default()
    }
}

pub struct Editors {
    layout: DeferredLayout,
    pub compositor: crate::compositor::Compositor,
    /// Each tab owns a texture. The active one receives events from the host.
    pub on_demand: bool,
    pub retired: HashSet<usize>,
    /// A hidden, saved workspace can preload a newly linked document.
    /// An idle release, in contrast, should stay released.
    refreshing: HashSet<usize>,
    pub full: Option<usize>,
    pub tabs: HashMap<usize, Editor>,
    pub guard: Option<crate::documents::Guard>,
    pub deferred: HashMap<usize, Option<PathBuf>>,
    pub revert_video: bool,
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
    pub fn new(check: bool, on_demand: bool, gpu: Option<eframe::egui_wgpu::RenderState>) -> Self {
        let profiles = craft_adapter::ModuleHome::standard().root.join("editors");
        Self {
            layout: DeferredLayout::default(),
            compositor: crate::compositor::Compositor::new(gpu),
            full: None,
            on_demand,
            retired: HashSet::new(),
            refreshing: HashSet::new(),
            check,
            tabs: HashMap::new(),
            guard: None,
            deferred: HashMap::new(),
            revert_video: false,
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
                let checking = self.check;
                std::thread::spawn(move || {
                    let mut refresh = std::time::Instant::now();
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
                                if checking {
                                    eprintln!(
                                        "Native test visibility {:?}, minimized {:?}",
                                        host.is_visible(),
                                        host.is_minimized()
                                    );
                                }
                                wake.request_repaint();
                            }
                            if checking && !hidden && refresh.elapsed() > Duration::from_millis(150)
                            {
                                host.request_redraw();
                                refresh = std::time::Instant::now();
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
            // On macOS egui-winit updates its cached minimized field for a
            // viewport command, but not for a restore from the Dock. Prefer
            // the native answer so a restored editor resumes painting.
            self.minimized = window.is_visible() == Some(false)
                || window
                    .is_minimized()
                    .unwrap_or_else(|| ctx.input(|i| i.viewport().minimized == Some(true)));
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
        self.compositor.clear();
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
        self.persona != 0 && self.editors.full == Some(self.persona)
    }
    pub fn use_quick_tools(&mut self) {
        if self.persona == 1 {
            self.live = false;
            self.editors.seek = None;
        }
        self.editors.full = None;
        self.editors.compositor.clear();
        self.editors.hide_except(0);
    }
    pub fn has_session(&self, tab: usize) -> bool {
        self.editors
            .tabs
            .get(&tab)
            .is_some_and(|e| matches!(e.status().phase, Phase::Starting | Phase::Ready))
    }
    pub(crate) fn resume_editor(&mut self, tab: usize) {
        self.editors.full = Some(tab);
        self.editors.seek = None;
        self.switch(tab);
        self.player.suspend();
    }
    fn other_document(&self, tab: usize) -> bool {
        self.has_session(tab)
            && self.editors.tabs[&tab].launch.document != self.document(APPS[tab - 1])
    }
    pub(crate) fn close_editor(&mut self, tab: usize, replace: bool) {
        self.dialog = None;
        if self.editors.full == Some(tab) {
            self.use_quick_tools();
        }
        let Some(mut editor) = self.editors.tabs.remove(&tab) else {
            if replace && self.persona == tab {
                self.open_editor();
            }
            return;
        };
        if !replace {
            self.editors.retired.insert(tab);
        }
        editor.hide();
        self.start(
            crate::app::Busy::Editor,
            &format!("Loading the saved {} document", PERSONAS[tab]),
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
    pub fn switch_document(&mut self, tab: usize, index: Option<usize>) {
        if self.busy.is_some() || self.persona != tab || !self.check_editor_draft(tab) {
            return;
        }
        self.editors
            .deferred
            .insert(tab, self.document(APPS[tab - 1]));
        self.protect_documents(crate::documents::Transition::Document { tab, index });
    }
    pub fn open_editor(&mut self) {
        if self.project.is_none() || !self.check_editor_draft(self.persona) {
            self.live = false;
            return;
        }
        if self.other_document(self.persona) {
            self.switch_document(self.persona, None);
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
            if closed && self.editors.refreshing.remove(&tab) {
                self.editors.retired.remove(&tab);
                return false;
            }
            if closed {
                self.editors.retired.insert(tab);
            }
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
            if self.smoke.is_none() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
    }
    pub fn update_session_visibility(&mut self) {
        let selected = if self.full_editor() { self.persona } else { 0 };
        let delay = self
            .editors
            .idle_override
            .unwrap_or_else(|| self.preferences.sessions.limit());
        self.editors.refreshing.clear();
        if !self.editors.on_demand
            && self.busy.is_none()
            && self.dialog.is_none()
            && self.editors.guard.is_none()
            && self.editors.following.is_none()
            && self.editors.pending.is_none()
        {
            for (&tab, editor) in &self.editors.tabs {
                // Only use the asynchronous, clean-only retirement probe.
                // A hidden tab cannot ask for a decision. Photo and Animation
                // require a foreground close event, so leave those alone.
                if tab != self.persona
                    && !matches!(editor.launch.app, App::Photo | App::Animation)
                    && let Some(path) = self.document(editor.launch.app)
                    && editor.launch.document.as_ref() != Some(&path)
                    && self.editors.deferred.get(&tab) != Some(&Some(path))
                {
                    self.editors.refreshing.insert(tab);
                }
            }
        }
        for (&tab, editor) in &mut self.editors.tabs {
            // A modal can obscure the active document. Never count it as
            // abandoned and never retire an editor an agent is working in.
            editor.set_idle_limit(
                if selected == tab || self.busy.is_some() || self.dialog.is_some() {
                    Duration::MAX
                } else if self.editors.refreshing.contains(&tab) {
                    Duration::ZERO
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
                self.switch_document(self.persona, None);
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
            self.switch_document(self.persona, Some(index));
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
                        ui_kit::image(ui, tex, rect, 2);
                    }
                    if ui_kit::choice(ui, t, &title, i == selected) {
                        self.dialog = None;
                        if i != selected {
                            self.switch_document(tab, Some(i));
                        }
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
    /// Draw the first frame at the persona's content size even in Studio.
    /// A window-sized texture would stretch during the first tab switch.
    pub fn prewarm(&mut self, ctx: &Context) {
        if self.editors.guard.is_some() {
            return;
        }
        // A completed render or a changed version can replace the document
        // after the blank editor has already warmed. Never overwrite a veto.
        let tab = self.persona;
        if self.full_editor()
            && self.other_document(tab)
            && self.busy.is_none()
            && self.dialog.is_none()
            && self.editors.pending.is_none()
            && self.editors.following.is_none()
            && self.editors.deferred.get(&tab) != Some(&self.document(APPS[tab - 1]))
        {
            self.switch_document(tab, None);
            return;
        }
        if self.editors.on_demand
            || self.editors.minimized
            || !self.store.ready
            || self.busy.is_some()
            || self.editors.compositor.device().is_none()
            || self.editors.exit_confirmed
        {
            return;
        }
        let viewport = ctx.content_rect();
        let scale = ctx.pixels_per_point();
        let change = self
            .editors
            .layout
            .update(viewport, scale, self.docks, Instant::now());
        let active = self.full_editor().then_some(tab);
        if let LayoutChange::Wait(delay) = change {
            ctx.request_repaint_after(delay);
        }
        for n in 1..=APPS.len() {
            if !self.available.contains(&n)
                || self.editors.retired.contains(&n)
                || (change != LayoutChange::Resize && self.editors.tabs.contains_key(&n))
            {
                continue;
            }
            let rect = self.docks.0[n].editor_rect(viewport);
            if !rect.is_positive() {
                continue;
            }
            let pane = self.editors.rect(rect, scale).hidden();
            if let Some(editor) = self.editors.tabs.get_mut(&n) {
                if !editor.pane().visible && active != Some(n) {
                    editor.input(pane_input(n, pane, scale));
                    editor.place(pane);
                }
            } else {
                self.launch_editor(n, pane, ctx);
            }
        }
    }

    fn launch_editor(&mut self, n: usize, pane: Pane, ctx: &Context) {
        let app = APPS[n - 1];
        let root = self
            .project
            .as_ref()
            .map(|p| p.root.clone())
            .unwrap_or_else(|| self.editors.profiles.join("untitled"));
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
        let launch = Launch {
            app,
            binary: app.desktop(),
            root,
            profile,
            document,
            sequence: None,
            recovery: n != 1 || !std::mem::take(&mut self.editors.revert_video),
            checking: self.editors.check,
            seek: if app == App::Video && pane.visible {
                self.editors.seek.take()
            } else {
                None
            },
        };
        let wake = ctx.clone();
        self.editors.tabs.insert(
            n,
            Editor::start_in_window(
                launch,
                pane,
                self.editors.suspended.clone(),
                self.editors.compositor.device(),
                move || wake.request_repaint(),
            ),
        );
        self.editors.tabs[&n].input(pane_input(n, pane, ctx.pixels_per_point()));
    }

    pub fn native_editor(&mut self, ui: &mut Ui) -> bool {
        let n = self.persona;
        let app = APPS[n - 1];
        let pane = self
            .editors
            .rect(ui.max_rect(), ui.ctx().pixels_per_point());
        let ctx = ui.ctx().clone();
        let mut restart = false;
        let other = self.other_document(n);
        if !self.editors.tabs.contains_key(&n) {
            if self.busy == Some(crate::app::Busy::Editor) || self.editors.guard.is_some() {
                ui.spinner();
                return true;
            }
            self.launch_editor(n, pane, &ctx);
        }
        let editor = self.editors.tabs.get_mut(&n).unwrap();
        let state = editor.status();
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
        if matches!(state.phase, Phase::Starting | Phase::Ready)
            && self.editors.compositor.paint(
                ui,
                n,
                editor,
                self.dialog.is_none() && !self.sheets.active() && !self.editors.minimized,
            )
        {
            return true;
        }
        // The placeholder belongs to the host. Never send its Restart or
        // Install click to a process whose last texture is still cached.
        self.editors.compositor.clear();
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
                ui.spinner();
                ui.label(label("Preparing the first frame", 13., t.muted));
            }
        });
        if restart {
            let mut launch = editor.launch.clone();
            launch.recovery = true;
            launch.sequence = state.sequence;
            self.editors.tabs.insert(
                n,
                Editor::start_in_window(
                    launch,
                    pane,
                    self.editors.suspended.clone(),
                    self.editors.compositor.device(),
                    move || ctx.request_repaint(),
                ),
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::Docks;
    use egui::{Pos2, vec2};

    #[test]
    fn inactive_editor_resize_tracks_dpi_and_trailing_edge_of_window_drags() {
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1300., 820.));
        let small = Rect::from_min_size(Pos2::ZERO, vec2(980., 660.));
        let mut layout = DeferredLayout::default();
        let start = Instant::now();
        let step = DeferredLayout::DELAY;
        let docks = Docks::default();
        assert_eq!(
            layout.update(viewport, 1., docks, start),
            LayoutChange::Stable
        );
        assert_eq!(
            layout.update(small, 1., docks, start),
            LayoutChange::Wait(step)
        );
        let changed = start + step / 2;
        assert_eq!(
            layout.update(small, 2., docks, changed),
            LayoutChange::Wait(step)
        );
        assert_eq!(
            layout.update(small, 2., docks, start + step),
            LayoutChange::Wait(step / 2)
        );
        let ready = changed + step;
        assert_eq!(layout.update(small, 2., docks, ready), LayoutChange::Resize);
        assert_eq!(layout.update(small, 2., docks, ready), LayoutChange::Stable);
        assert_eq!(
            layout.update(small, 2., Docks::migrated(true), ready),
            LayoutChange::Wait(step)
        );
    }

    #[test]
    fn warmed_video_uses_the_visible_pane_scale_without_stealing_focus() {
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1300., 820.));
        let rect = Docks::default().0[1].editor_rect(viewport);
        let mut editors = Editors::new(false, false, None);
        editors.origin = [1920, -100];
        let pane = editors.rect(rect, 2.);
        assert_eq!(pane.position, [1920, 60]);
        assert_eq!(pane.size, [2024, 1432]);
        let warm = pane_input(1, pane.hidden(), 2.);
        assert!(!warm.focus);
        assert_eq!(warm.scale, 2. * crate::compositor::fit(1, rect.width()));
        assert_eq!(warm.scale, pane_input(1, pane, 2.).scale);
        assert!(pane_input(1, pane, 2.).focus);
    }
}
