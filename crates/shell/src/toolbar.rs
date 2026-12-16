//! Application, document strip and persistent status. No native editor chrome
//! is displaced when a progress label or a message appears.
use crate::app::{Busy, Dialog, Studio};
use egui::{
    Align, Align2, Layout, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, vec2,
};
use ui_kit::*;

struct VersionStrip {
    visible: usize,
    pitch: f32,
    overflow: bool,
    title: f32,
}

impl VersionStrip {
    fn layout(width: f32, versions: usize) -> Self {
        // Keep room for the document name. Condense the version tabs as a
        // group before putting the remaining cuts behind a single control.
        let pitch = ((width - 96.) / versions.max(1) as f32)
            .floor()
            .clamp(26., 34.);
        let overflow = 96. + versions as f32 * pitch > width && versions > 0 && width >= 70.;
        let room = width - if overflow { CONTROL + 2. } else { 0. };
        let visible = if overflow {
            (versions - 1).min(((room - 64.) / pitch).floor().max(0.) as usize)
        } else if width >= 70. {
            versions
        } else {
            0
        };
        let title = (room - visible as f32 * pitch).clamp(34., 210.);
        Self {
            visible,
            pitch,
            overflow,
            title,
        }
    }
}

#[test]
fn a_narrow_document_strip_keeps_access_to_every_version() {
    let tabs = VersionStrip::layout(230., 5);
    assert_eq!(tabs.visible, 5);
    assert!(!tabs.overflow);
    assert!(tabs.title >= 96.);
    for width in 36..=560 {
        for versions in 0..=10 {
            let width = width as f32;
            let s = VersionStrip::layout(width, versions);
            let size =
                s.title + s.visible as f32 * s.pitch + if s.overflow { CONTROL + 2. } else { 0. };
            assert!(size <= width && s.visible <= versions && s.pitch >= 26.);
            if width >= 70. {
                assert_eq!(s.overflow, s.visible < versions);
            }
        }
    }
}

impl Studio {
    pub fn topbar(&mut self, ui: &mut Ui) {
        if let Some(test) = &mut self.smoke {
            test.version_menu = None;
        }
        let t = self.t;
        let width = ui.available_width();
        ui.spacing_mut().item_spacing.x = 4.;
        let (r, about) = ui.allocate_exact_size(vec2(24., 24.), Sense::click());
        mark(ui.painter(), r, t);
        about.widget_info(|| WidgetInfo::labeled(Role::Button, true, "About Cutroom"));
        if about.has_focus() {
            ui.painter().rect_stroke(
                r.expand(2.),
                6,
                Stroke::new(2., t.accent),
                StrokeKind::Outside,
            );
        }
        if about.on_hover_text("About Cutroom").clicked() {
            self.dialog = Some(Dialog::About);
        }
        let count = if self.pro { self.available.len() } else { 1 };
        if width > 1170. || count < 5 {
            ui.label(heading(&project::BRAND.name, 14., t.text));
        }
        self.application_menu(ui, width < 1140. && count >= 5);
        ui.add_space(4.);
        let agent = self.agent_name().to_string();
        let label_width = ui
            .painter()
            .layout_no_wrap(agent.clone(), regular(12.), t.text)
            .size()
            .x
            .ceil();
        let named = label_width <= 155. && (width > 1140. || count < 5);
        let right = 196. + if named { label_width + 10. } else { 0. };
        let room = ui.available_width() - right - if width < 1130. { 82. } else { 122. };
        let tools = toolbar(
            ui,
            t,
            &self.available[..count],
            self.persona,
            std::array::from_fn(|n| {
                self.editors
                    .tabs
                    .get(&n)
                    .is_some_and(|e| e.status().saved == Some(false))
            }),
            room,
        );
        if let Some(n) = tools.selected {
            self.switch(n);
        }
        self.store.plus = Some(tools.plus);
        if tools.open_store {
            self.open_modules();
        }
        self.toolbar = Some(tools);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button(ui, t, "Export", Some(Icon::Export), Kind::Primary)
                .on_hover_text("Choose formats and export the current project")
                .clicked()
            {
                self.open_export();
            }
            let toggle = if self.store.first_run {
                "Hide tool suggestions"
            } else if self.side {
                "Hide agent panel"
            } else {
                "Show agent panel"
            };
            if glyph(ui, t, Icon::Panel, toggle) {
                self.show_panel(!self.side);
            }
            if glyph(ui, t, Icon::Settings, "Appearance and layout") {
                self.dialog = Some(Dialog::Appearance);
            }
            let choose = format!("Choose an agent · {agent}");
            if named_button(
                ui,
                t,
                if named { &agent } else { "" },
                Some(Icon::Agent),
                Kind::Ghost,
                &choose,
            )
            .on_hover_text(choose)
            .clicked()
            {
                self.dialog = Some(Dialog::Agents);
            }
            let area = ui.available_rect_before_wrap().shrink2(vec2(6., 0.));
            if area.width() >= 36. {
                self.document_tabs(ui, area);
            }
        });
    }
    fn document_tabs(&mut self, ui: &mut Ui, area: Rect) {
        let t = self.t;
        let text = self
            .project
            .as_ref()
            .map(|p| p.settings.name.as_str())
            .unwrap_or("Untitled");
        let file = self
            .editors
            .tabs
            .get(&self.persona)
            .and_then(|e| e.launch.document.as_ref())
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str());
        let title = if self.full_editor() {
            file.unwrap_or(text)
        } else {
            text
        };
        let mut nav = ui.new_child(
            UiBuilder::new()
                .id_salt("document tabs")
                .layout(Layout::left_to_right(Align::Center))
                .max_rect(area),
        );
        nav.set_clip_rect(area.intersect(ui.clip_rect()));
        nav.spacing_mut().item_spacing.x = 2.;
        let show_cuts =
            matches!(self.persona, 0 | 1 | 4) && !self.plans.is_empty() && !self.revised_brief();
        let strip =
            VersionStrip::layout(area.width(), if show_cuts { self.plans.len() } else { 0 });
        let dirty = self.workspace.pending().is_some()
            || self.board_changes.pending().is_some()
            || self
                .editors
                .tabs
                .get(&self.persona)
                .is_some_and(|e| e.status().saved == Some(false));
        let (r, doc) = nav.allocate_exact_size(vec2(strip.title, 28.), Sense::click());
        doc.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Projects · {text}")));
        let p = nav.painter();
        p.rect_filled(r, 4, if doc.hovered() { t.hover } else { t.card });
        if doc.has_focus() {
            p.rect_stroke(r, 4, Stroke::new(2., t.accent), StrokeKind::Inside);
        }
        let start = r.left_center();
        let l = if r.width() >= 108. { 26. } else { 6. };
        if l > 8. {
            icon(p, start + vec2(14., 0.), 14., Icon::File, t.muted);
        }
        let c = r.right_center() - vec2(12., 0.);
        icon(p, c, 14., Icon::Down, t.muted);
        if dirty {
            p.circle_filled(c - vec2(12., 0.), 3., t.warning);
        }
        let title_max = (r.width() - l - if dirty { 32. } else { 22. }).max(1.);
        let mut job = egui::text::LayoutJob::simple_singleline(title.into(), regular(12.), t.text);
        job.wrap.max_width = title_max;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = nav.fonts_mut(|f| f.layout_job(job));
        p.galley(start + vec2(l, -galley.size().y / 2.), galley, t.text);
        let mut hint = if title == text {
            format!("{text} · Open projects")
        } else {
            format!("{text} / {title} · Choose a document")
        };
        if dirty {
            hint.push_str("\nUnsaved changes");
        }
        if doc.on_hover_text(hint).clicked() {
            self.dialog = Some(
                if self.full_editor() && self.approved && self.persona <= 4 {
                    Dialog::Documents
                } else {
                    Dialog::Projects
                },
            );
        }
        let start = self
            .selected
            .saturating_sub(strip.visible.saturating_sub(1));
        for n in start..(start + strip.visible).min(self.plans.len()) {
            let active = self.selected == n;
            let plan = &self.plans[n];
            let (bounds, tab) = nav.allocate_exact_size(
                vec2(strip.pitch - 2., 28.),
                if self.busy.is_none() {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            tab.widget_info(|| {
                WidgetInfo::selected(
                    Role::Button,
                    self.busy.is_none(),
                    active,
                    format!("Open version {}", n + 1),
                )
            });
            let p = nav.painter();
            if active || tab.hovered() {
                p.rect_filled(bounds, 3, if active { t.selected } else { t.hover });
            }
            if active {
                p.hline(
                    bounds.x_range(),
                    bounds.bottom() - 1.,
                    Stroke::new(2., t.accent),
                );
            }
            if tab.has_focus() {
                p.rect_stroke(bounds, 3, Stroke::new(2., t.accent), StrokeKind::Inside);
            }
            if self.workspace.has_draft(n) || self.board_changes.changed(n) {
                p.circle_filled(bounds.right_top() + vec2(-4., 4.), 2., t.warning);
            }
            p.text(
                bounds.center(),
                Align2::CENTER_CENTER,
                plan.id.to_uppercase(),
                bold(11.),
                if active { t.accent } else { t.muted },
            );
            if tab
                .on_hover_text(format!(
                    "{} · {}",
                    plan.strategy.title(),
                    duration(plan.duration())
                ))
                .clicked()
                && !active
                && self.busy.is_none()
            {
                self.show_version(n);
            }
        }
        if strip.overflow {
            let more = nav.add_enabled_ui(self.busy.is_none(), |ui| {
                glyph(ui, t, Icon::More, "Show all versions")
            });
            if let Some(test) = &mut self.smoke {
                test.version_menu = Some(more.response.rect);
            }
            if more.inner {
                self.dialog = Some(Dialog::Cuts);
            }
        }
    }
    pub fn status_bar(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.spacing_mut().item_spacing.x = 6.;
        let busy = self.busy.is_some();
        let error = self.error.is_some();
        let message = error || !self.status.is_empty();
        let (r, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
        if busy && !error {
            ui.put(r, egui::Spinner::new().size(12.).color(t.accent));
        } else {
            icon(
                ui.painter(),
                r.center(),
                14.,
                if error {
                    Icon::Alert
                } else if message {
                    Icon::Complete
                } else {
                    Icon::Lock
                },
                if error { t.error } else { t.dim },
            );
        }
        let copy = if let Some(error) = &self.error {
            error.clone()
        } else if !self.status.is_empty() {
            self.status.clone()
        } else if busy {
            self.progress.0.clone()
        } else if self.project.is_some() {
            format!(
                "{} sources  ·  {} {}",
                self.lib.media.len(),
                self.plans.len(),
                if self.plans.len() == 1 {
                    "version"
                } else {
                    "versions"
                }
            )
        } else {
            "Ready".into()
        };
        let text_width = (ui.available_width()
            - if message {
                92.
            } else if busy {
                334.
            } else {
                240.
            })
        .max(60.);
        ui.allocate_ui_with_layout(
            vec2(text_width, 20.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(label(
                        &copy,
                        12.,
                        if error {
                            t.error
                        } else if message {
                            t.text
                        } else {
                            t.muted
                        },
                    ))
                    .truncate(),
                )
                .on_hover_text(&copy);
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (r, response) = ui.allocate_exact_size(vec2(22., 20.), Sense::click());
            let name = if message {
                "Dismiss"
            } else {
                "Keyboard shortcuts"
            };
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            if response.hovered() || response.has_focus() {
                ui.painter().rect_filled(r, 3, t.hover);
            }
            icon(
                ui.painter(),
                r.center(),
                16.,
                if message { Icon::Close } else { Icon::Keyboard },
                t.muted,
            );
            if response.on_hover_text(name).clicked() {
                if message {
                    self.status.clear();
                    self.error = None;
                } else {
                    self.dialog = Some(Dialog::Shortcuts);
                }
            }
            if !message {
                if busy {
                    if !matches!(self.busy, Some(Busy::Editor | Busy::Install))
                        && choice(ui, t, "Stop", false)
                    {
                        self.stop();
                    }
                    ui.add(
                        egui::ProgressBar::new(self.progress.1.clamp(0., 1.))
                            .desired_height(4.)
                            .desired_width(108.)
                            .fill(t.accent),
                    );
                } else if self.approved
                    && let Some(p) = self.plans.get(self.selected)
                {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}   /   {}",
                            duration(self.player.time),
                            duration(p.duration())
                        ))
                        .monospace()
                        .size(12.)
                        .color(t.muted),
                    );
                } else {
                    ui.label(label("Keyboard shortcuts", 11., t.dim));
                }
            }
        });
    }
}
