use crate::{
    app::{Busy, Dialog, Studio},
    worker::Message,
};
use egui::{
    Align, Align2, CentralPanel, Frame, Layout, Margin, Modal, Panel, Rect, ScrollArea, Sense,
    Stroke, Ui, pos2, vec2,
};
use ui_kit::*;
fn strip(t: Palette, pad: i8) -> Frame {
    Frame::NONE
        .fill(t.panel)
        .inner_margin(Margin::symmetric(pad, 0))
}
fn divider(ui: &mut Ui, t: Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(12., 24.), Sense::hover());
    ui.painter()
        .vline(r.center().x, r.y_range(), Stroke::new(1., t.edge));
}
const CONTEXT: [&[&str]; 7] = [
    &STEPS,
    &["Timeline", "Find a take", "Review cuts"],
    &["Compositions", "Title", "Missing shots"],
    &["Thumbnails (3)", "Apply brand kit"],
    &["Mix", "Check levels", "Duck music"],
    &["Artwork", "Logo"],
    &["Scenes", "Keyframes"],
];
impl Studio {
    pub fn chrome(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.painter().rect_filled(ui.max_rect(), 0, t.bg);
        Panel::top("topbar")
            .exact_size(66.)
            .frame(strip(t, 20))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| self.topbar(ui));
            });
        Panel::top("context")
            .exact_size(50.)
            .frame(strip(t, 20))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| self.context(ui));
            });
        if self.error.is_some() || !self.status.is_empty() {
            Panel::bottom("message")
                .exact_size(42.)
                .frame(strip(t, 20))
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        let text = self.error.as_ref().unwrap_or(&self.status);
                        ui.label(label(
                            text,
                            13.,
                            if self.error.is_some() {
                                t.warning
                            } else {
                                t.strong
                            },
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if glyph(ui, t, Icon::Close, "Dismiss") {
                                self.status.clear();
                                self.error = None;
                            }
                        });
                    });
                });
        }
        if self.side {
            let width = (ui.available_width() * 0.235).clamp(258., 322.);
            Panel::right("assistant")
                .show_separator_line(false)
                .resizable(false)
                .exact_size(width)
                .frame(
                    Frame::NONE
                        .fill(t.panel)
                        .inner_margin(Margin::same(17))
                        .outer_margin(Margin {
                            left: 2,
                            right: 14,
                            top: 16,
                            bottom: 16,
                        })
                        .corner_radius(24)
                        .stroke(Stroke::new(1., t.edge)),
                )
                .show(ui, |ui| self.assistant(ui));
        }
        CentralPanel::no_frame()
            .frame(Frame::NONE.fill(t.bg))
            .show(ui, |ui| {
                if self.persona == 0 {
                    self.studio(ui);
                } else {
                    self.editor(ui);
                }
            });
        self.dialogs(ui);
    }
    fn topbar(&mut self, ui: &mut Ui) {
        let t = self.t;
        let width = ui.available_width();
        ui.spacing_mut().item_spacing.x = 5.;
        let (r, res) = ui.allocate_exact_size(vec2(30., 30.), Sense::click());
        mark(ui.painter(), r, t);
        if res.on_hover_text("About").clicked() {
            self.dialog = Some(Dialog::About);
        }
        let count = if self.pro { self.available.len() } else { 1 };
        let brand = width >= 540. + count as f32 * 97.;
        if brand {
            ui.add_space(2.);
            ui.label(heading(&project::BRAND.name, 19., t.text));
        }
        ui.add_space(if brand { 13. } else { 5. });
        let agent = self.agent_name().to_owned();
        let name_width = ui
            .painter()
            .layout_no_wrap(agent.clone(), bold(13.), t.text)
            .size()
            .x;
        let show_name =
            name_width <= 142. && ui.available_width() > count as f32 * 90. + 341. + name_width;
        let reserve = 250. + if show_name { name_width + 18. } else { 0. };
        let rail = toolbar(
            ui,
            t,
            &self.available[..count],
            self.persona,
            ui.available_width() - reserve,
        );
        if let Some(tool) = rail.selected {
            self.switch(tool);
        }
        self.store.plus = Some(rail.plus);
        if rail.open_store {
            self.store.selected = None;
            self.store.confirm = None;
            self.store.agent_tab = false;
            self.store.message.clear();
            self.dialog = Some(Dialog::Store);
        }
        self.toolbar = Some(rail);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button(ui, t, "Export", Some(Icon::Export), Kind::Primary).clicked() {
                self.switch(0);
                if self.revised_brief() {
                    self.step = 1;
                } else if self.approved {
                    self.step = 4;
                } else {
                    self.step = if self.project.is_none() {
                        0
                    } else if self.plans.is_empty() {
                        1
                    } else {
                        2
                    };
                    self.status =
                        "Approve the storyboard and render a preview to unlock export.".into();
                }
            }
            ui.add_space(5.);
            if glyph(
                ui,
                t,
                Icon::Panel,
                if self.side {
                    "Hide agent panel"
                } else {
                    "Show agent panel"
                },
            ) {
                self.side = !self.side;
            }
            if glyph(
                ui,
                t,
                Icon::Settings,
                "Appearance · Choose a theme or switch color modes",
            ) {
                self.dialog = Some(Dialog::Appearance);
            }
            divider(ui, t);
            if button(
                ui,
                t,
                if show_name { &agent } else { "" },
                Some(Icon::Agent),
                Kind::Ghost,
            )
            .on_hover_text(format!("Choose an agent · {agent}"))
            .clicked()
            {
                self.dialog = Some(Dialog::Agents);
            }
        });
    }
    fn context(&mut self, ui: &mut Ui) {
        let t = self.t;
        if self.persona == 0 {
            ui.spacing_mut().item_spacing.x = 5.;
            for (i, &step) in STEPS.iter().enumerate() {
                let active = i == self.step;
                let enabled = self.can_step(i);
                let color = if active {
                    t.strong
                } else if enabled {
                    t.text
                } else {
                    t.dim
                };
                let font = if active { bold(13.) } else { regular(13.) };
                let w = ui
                    .painter()
                    .layout_no_wrap(step.into(), font.clone(), color)
                    .size()
                    .x;
                let (r, resp) = ui.allocate_exact_size(
                    vec2(w + 37., 32.),
                    if enabled {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                let c = pos2(r.min.x + 12., r.center().y);
                let done = i < 4 && self.can_step(i + 1);
                let painter = ui.painter();
                if done {
                    painter.circle_filled(c, 9., t.selected);
                    icon(painter, c, 12., Icon::Check, t.strong);
                } else {
                    painter.circle_stroke(c, 8.5, Stroke::new(1., color));
                    painter.text(
                        c,
                        Align2::CENTER_CENTER,
                        (i + 1).to_string(),
                        bold(10.),
                        color,
                    );
                }
                painter.text(
                    pos2(r.min.x + 28., c.y),
                    Align2::LEFT_CENTER,
                    step,
                    font,
                    color,
                );
                if active {
                    painter.hline(r.x_range(), r.bottom() + 7., Stroke::new(2., t.strong));
                }
                if enabled
                    && resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                {
                    self.step = i;
                }
                if i + 1 < STEPS.len() {
                    ui.label(label("›", 17., t.edge.lerp_to_gamma(t.dim, 0.65)));
                }
            }
        } else {
            let pos = self.persona;
            ui.label(heading(PERSONAS[pos], 14., t.text));
            divider(ui, t);
            for (i, &s) in CONTEXT[pos].iter().enumerate() {
                if ghost(ui, t, s) {
                    self.editor_action(pos, i);
                }
            }
            if self.persona == pos {
                self.editor_publication(ui);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let pro = toggle(
                ui,
                t,
                ["Simple", "Pro"],
                self.pro,
                [
                    "Focus on the guided Studio workflow",
                    "Show all editor tabs and advanced controls",
                ],
            );
            if pro != self.pro {
                self.pro = pro;
                if !pro {
                    self.switch(0);
                }
            }
            if let Some(p) = &self.project
                && ui.available_width() > 220.
            {
                ui.add_space(14.);
                ui.add(egui::Label::new(label(&p.settings.name, 12., t.muted)).truncate());
            }
        });
    }
    fn assistant(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(20., 20.), Sense::hover());
            icon(ui.painter(), r.center(), 20., Icon::Agent, t.strong);
            ui.label(heading("Agent", 16., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if glyph(ui, t, Icon::Close, "Collapse panel") {
                    self.side = false;
                }
                if self.pro
                    && ui
                        .checkbox(&mut self.live, "Live")
                        .on_hover_text("Follow edits in Video")
                        .changed()
                    && self.live
                {
                    self.switch(1);
                }
            });
        });
        line(ui, t);
        ui.add_space(7.);
        let busy = self.busy.is_some();
        let bottom = if busy { 156. } else { 112. };
        let feed_height = (ui.available_height() - bottom).max(150.);
        ScrollArea::vertical()
            .id_salt("notes")
            .stick_to_bottom(!self.notes.is_empty())
            .max_height(feed_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.notes.is_empty() {
                    ui.label(heading("Ready when you are", 15., t.text));
                    ui.label(label(
                        "Add footage to get started. You’ll review the story before it renders.",
                        13.5,
                        t.muted,
                    ));
                    ui.add_space(15.);
                    for (glyph, title, copy) in [
                        (
                            Icon::Folder,
                            "Organize your clips",
                            "Find takes and spot missing shots.",
                        ),
                        (
                            Icon::Studio,
                            "Explore different cuts",
                            "Compare storyboards side by side.",
                        ),
                        (
                            Icon::Export,
                            "Keep every layer",
                            "Use Pro for the timeline, graphics and audio mix.",
                        ),
                    ] {
                        ui.horizontal_top(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(32., 32.), Sense::hover());
                            ui.painter().rect_filled(r, 16, t.selected);
                            icon(ui.painter(), r.center(), 17., glyph, t.strong);
                            ui.add_space(1.);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 4.;
                                ui.label(heading(title, 13., t.text));
                                ui.label(label(copy, 12.5, t.dim));
                            });
                        });
                        ui.add_space(7.);
                    }
                } else {
                    for (i, note) in self.notes.iter().enumerate() {
                        let latest = i + 1 == self.notes.len();
                        ui.horizontal_top(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
                            if latest && busy {
                                ui.put(r, egui::Spinner::new().size(13.).color(t.accent));
                            } else {
                                icon(ui.painter(), r.center(), 14., Icon::Check, t.strong);
                            }
                            ui.add(
                                egui::Label::new(label(
                                    note,
                                    13.,
                                    if latest { t.text } else { t.muted },
                                ))
                                .wrap(),
                            );
                        });
                        ui.add_space(4.);
                    }
                }
            });
        if let Some((reason, tx)) = self.approval.clone() {
            ui.label(label(reason, 13., t.warning));
            ui.horizontal(|ui| {
                for (text, val) in [("Allow once", true), ("Decline", false)] {
                    if choice(ui, t, text, false) {
                        let _ = tx.send(val);
                        self.approval = None;
                    }
                }
            });
        } else if self.busy == Some(Busy::Install) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(label("Updating modules…", 13., t.muted));
            });
        } else if busy {
            ui.add(egui::Label::new(label(&self.progress.0, 12.5, t.muted)).wrap());
            ui.add(
                egui::ProgressBar::new(self.progress.1)
                    .fill(t.accent)
                    .desired_height(5.),
            );
            ui.horizontal(|ui| {
                if self.busy != Some(Busy::Index)
                    && button(
                        ui,
                        t,
                        if self.paused { "Resume" } else { "Pause" },
                        Some(if self.paused { Icon::Play } else { Icon::Pause }),
                        Kind::Secondary,
                    )
                    .clicked()
                {
                    self.pause();
                }
                if button(ui, t, "Stop", Some(Icon::Stop), Kind::Ghost).clicked() {
                    self.stop();
                }
            });
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(15., 15.), Sense::hover());
                icon(ui.painter(), r.center(), 15., Icon::Lock, t.dim);
                ui.label(label(
                    if matches!(self.agent.as_str(), "rules" | "mock") {
                        "Local processing"
                    } else {
                        "External agent selected"
                    },
                    12.,
                    t.dim,
                ));
            });
            line(ui, t);
            if button(ui, t, self.agent_name(), Some(Icon::Agent), Kind::Secondary).clicked() {
                self.dialog = Some(Dialog::Agents);
            }
        });
    }
    fn dialogs(&mut self, ui: &mut Ui) {
        let Some(dialog) = self.dialog else { return };
        let mut open = true;
        let t = self.t;
        let name = match dialog {
            Dialog::Documents => match self.persona {
                1 => "Choose a timeline",
                2 => "Choose a composition",
                3 => "Choose a cover",
                4 => "Choose a mix",
                _ => "Choose a document",
            },
            Dialog::Sound => "Music under dialogue",
            Dialog::ChangeDocument { .. } => "Switch documents?",
            Dialog::Narration => "Narration and captions",
            Dialog::Brand => "Brand kit",
            Dialog::Styles => "Style library",
            Dialog::Script => "Script",
            Dialog::Library => "My templates",
            Dialog::Save => "Name your preset",
            Dialog::Hooks => "Hook lab",
            Dialog::Mix => "Mix and match",
            Dialog::History => "Edit history",
            Dialog::Appearance => "Appearance",
            Dialog::Store => "Modules",
            Dialog::Needs => "Editors needed for this project",
            Dialog::Agents => "Choose an agent",
            Dialog::About => "About",
        };
        let width = match dialog {
            Dialog::Appearance => 577.,
            Dialog::Store | Dialog::Hooks | Dialog::Styles => 604.,
            Dialog::Brand | Dialog::History | Dialog::Narration => 678.,
            _ => 480.,
        };
        let frame = Frame::window(ui.style())
            .corner_radius(26)
            .fill(t.panel)
            .stroke(Stroke::new(1., t.edge))
            .inner_margin(20);
        let height = ui.ctx().content_rect().height();
        let id = egui::Id::unique(("dialog", name));
        let modal = Modal::new(id)
            .area(Modal::default_area(id).default_size(vec2(width + 42., height - 24.)))
            .backdrop_color(egui::Color32::from_black_alpha(if t.light {
                52
            } else {
                72
            }))
            .frame(frame)
            .show(ui.ctx(), |ui| {
                ui.set_width(width);
                // A temporary progress indicator can shrink a modal. Always
                // let the next page grow back to the current viewport.
                ui.set_max_height(height - 64.);
                ui.horizontal(|ui| {
                    ui.label(heading(name, 21., t.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        open = !glyph(ui, t, Icon::Close, "Close dialog");
                    });
                });
                line(ui, t);
                ui.add_space(4.);
                ScrollArea::vertical()
                    .id_salt(name)
                    .max_height(height - 128.)
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.dialog_body(ui, dialog));
            });
        if !open || modal.should_close() {
            self.dialog = None;
        }
    }
    fn dialog_body(&mut self, ui: &mut Ui, dialog: Dialog) {
        match dialog {
            Dialog::Documents => self.documents_dialog(ui),
            Dialog::Sound => self.sound_dialog(ui),
            Dialog::ChangeDocument { tab, index } => self.change_document_dialog(ui, tab, index),
            Dialog::Narration => self.narration_dialog(ui),
            Dialog::About => {
                let t = self.t;
                ui.label(heading(&project::BRAND.name, 28., t.text));
                ui.label(label(
                    format!("Version {}", env!("CARGO_PKG_VERSION")),
                    13.,
                    t.dim,
                ));
                ui.label("Built on open-source FilmCraft, EffectCraft, PhotoCraft, SoundCraft, VectorCraft and AniCraft (MIT/Apache-2.0).");
                ui.label(label(
                    "Interface type by the Inter Project Authors (SIL Open Font License).",
                    12.,
                    t.muted,
                ));
                if ghost(ui, t, "Appearance") {
                    self.dialog = Some(Dialog::Appearance);
                }
            }
            Dialog::Brand => self.brand_dialog(ui),
            Dialog::Styles => self.style_dialog(ui),
            Dialog::Script => self.script_dialog(ui),
            Dialog::Library => self.library_dialog(ui),
            Dialog::Save => self.save_dialog(ui),
            Dialog::Hooks => self.hook_dialog(ui),
            Dialog::Mix => self.mix_dialog(ui),
            Dialog::History => self.history_dialog(ui),
            Dialog::Appearance => self.appearance_dialog(ui),
            Dialog::Agents => self.agents_dialog(ui),
            Dialog::Needs => self.needs(ui),
            Dialog::Store => self.store(ui),
        }
    }
    fn agents_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(label("Local editing keeps your footage on this device. An external agent can send text and tool results to its provider.", 13., t.muted));
        ui.horizontal(|ui| {
            if choice(ui, t, "Local editor", self.agent == "rules") {
                self.agent = "rules".into();
                self.dialog = None;
            }
            if choice(ui, t, "Scripted agent", self.agent == "mock") {
                self.agent = "mock".into();
                self.dialog = None;
            }
        });
        ui.add_space(6.);
        line(ui, t);
        ui.label(heading("On this computer", 14., t.text));
        for detected in &self.agents {
            let name = detected
                .adapter
                .as_ref()
                .map_or_else(|| detected.id.clone(), |a| a.name.clone());
            ui.horizontal(|ui| {
                ui.label(&name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if choice(ui, t, if detected.adapter.is_some() { "Select" } else { "Get adapter" }, self.agent == detected.id) {
                        if detected.adapter.is_some() {
                            self.agent = detected.id.clone();
                            self.dialog = None;
                        } else {
                            let id = detected.id.clone();
                            self.busy = Some(Busy::Install);
                            self.bus.do_work("The adapter could not be installed. Check the agent CLI, sign in and retry.", move |bus| {
                                let dir = acp_client::data_dir()?;
                                let registry = acp_client::Registry::load(&dir)?;
                                let selected = registry.entry(&id).ok_or_else(|| anyhow::anyhow!("No matching adapter"))?;
                                bus.send(Message::Installed(selected.install(&dir)?));
                                Ok(())
                            });
                        }
                    }
                });
            });
        }
        if button(ui, t, "Add agent", Some(Icon::Plus), Kind::Secondary).clicked() {
            self.bus.do_work(
                "The registry is unavailable. Check your connection and retry.",
                |bus| {
                    bus.send(Message::Catalog(
                        acp_client::Registry::load(&acp_client::data_dir()?)?.agents,
                    ));
                    Ok(())
                },
            );
        }
        if self.busy == Some(Busy::Install) {
            ui.spinner();
            ui.label("Installing the adapter…");
        }
        if !self.catalog.is_empty() {
            ui.add(
                egui::TextEdit::singleline(&mut self.agent_query)
                    .desired_width(f32::INFINITY)
                    .hint_text("Search the ACP Registry"),
            );
            ScrollArea::vertical().max_height(188.).show(ui, |ui| {
                for entry in &self.catalog {
                    if !entry.name.to_lowercase().contains(&self.agent_query.to_lowercase()) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        ui.label(label(format!("{}  ·  {}", entry.name, entry.version), 13., t.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if choice(ui, t, "Install", false) && self.busy.is_none() {
                                let agent = entry.clone();
                                self.busy = Some(Busy::Install);
                                self.bus.do_work("The installer stopped. Check compatibility and try another distribution.", move |bus| {
                                    bus.send(Message::Installed(agent.install(&acp_client::data_dir()?)?));
                                    Ok(())
                                });
                            }
                        });
                    });
                }
            });
        }
    }
    fn editor_action(&mut self, persona: usize, action: usize) {
        if self.project.is_none() {
            self.switch(0);
            self.step = 0;
            return;
        }
        if self.busy.is_some() {
            self.status =
                "Wait for the current task to finish or stop it in the agent panel.".into();
            return;
        }
        match (persona, action) {
            (1..=4, 0) if self.approved && (persona != 3 || self.report.is_some()) => {
                self.dialog = Some(Dialog::Documents);
                return;
            }
            (4, 1) if self.approved => {
                self.check_levels();
                return;
            }
            (4, 2) => {
                self.dialog = Some(Dialog::Sound);
                return;
            }
            (2, 1)
                if self.approved
                    && let Some(index) = self.plans.get(self.selected).and_then(|p| {
                        p.beats
                            .iter()
                            .flat_map(|b| &b.motion_graphics)
                            .position(|g| g.kind == planner::GraphicKind::Title)
                    }) =>
            {
                if index != self.editors.graphic {
                    self.dialog = Some(Dialog::ChangeDocument { tab: 2, index });
                } else {
                    self.status = "The opening title is already open. Save your changes before updating the graphic.".into();
                }
                return;
            }
            (6, 0) => {
                if let Some(p) = &self.project {
                    self.reveal(p.root.join("craft"));
                }
                return;
            }
            (6, 1) => {
                self.status =
                    "Select an animated layer in the editor, then add a keyframe at the playhead."
                        .into();
                return;
            }
            _ => {}
        }
        self.switch(0);
        self.step = match (persona, action) {
            (1, 1) => {
                self.find_take = true;
                self.filter = None;
                0
            }
            (2, 1) | (3, 1) | (5, 1) => {
                self.dialog = Some(Dialog::Brand);
                1
            }
            (2, 2) => {
                self.status =
                    "Choose what to do with each missing line below the style settings.".into();
                1
            }
            (3, 0) if self.can_step(4) => 4,
            (1, 2) if self.can_step(3) => 3,
            (5, 0) => {
                self.filter = Some(media_brain::Bin::Graphic);
                self.query.clear();
                0
            }
            _ if self.can_step(2) => 2,
            _ => 1,
        };
    }
    fn editor(&mut self, ui: &mut Ui) {
        if self.native_editor(ui) {
            return;
        }
        let t = self.t;
        let n = self.persona;
        let area = ui.max_rect();
        let c = area.center() - vec2(0., 75.);
        let badge = Rect::from_center_size(c, vec2(62., 62.));
        ui.painter().rect_filled(badge, 18, t.selected);
        icon(ui.painter(), c, 33., Icon::persona(n), t.strong);
        let heading = [
            "Studio",
            "Video timeline",
            "Motion graphics",
            "Photo covers",
            "Sound mix",
            "Vector artwork",
            "Animation scenes",
        ][n];
        ui.painter().text(
            c + vec2(0., 64.),
            Align2::CENTER_CENTER,
            heading,
            bold(26.),
            t.text,
        );
        let copy = if self.project.is_none() {
            "Start a project in Studio to work here."
        } else if self.approved {
            "Your editable projects are ready."
        } else {
            "Approve a storyboard in Studio to prepare the editable project."
        };
        ui.painter().text(
            c + vec2(0., 104.),
            Align2::CENTER_CENTER,
            copy,
            regular(14.),
            t.muted,
        );
        ui.add_space((area.height() * 0.5 + 64.).max(0.));
        ui.vertical_centered(|ui| {
            if let Some(p) = &self.project
                && self.approved
            {
                if action(ui, t, "Show project files") {
                    self.reveal(p.root.join("craft"));
                }
            } else if action(ui, t, "Go to Studio") {
                self.switch(0);
            }
        });
    }
}
