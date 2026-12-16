use crate::{
    app::{Busy, Dialog, Studio},
    worker::Message,
};
use egui::{
    Align, Align2, CentralPanel, Frame, Layout, Margin, Modal, Panel, Rect, ScrollArea, Sense,
    Stroke, Ui, vec2,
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
            .exact_size(56.)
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
        if !self.side
            || self.persona != 0
            || self.project.is_some()
            || self.busy.is_some()
            || self.dialog.is_some()
        {
            self.store.first_run = false;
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
                .show(ui, |ui| {
                    if self.store.first_run {
                        self.tool_offer(ui);
                    } else {
                        self.assistant(ui);
                    }
                });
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
        res.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "About"));
        if res.has_focus() {
            ui.painter().rect_stroke(
                r.expand(2.),
                10,
                Stroke::new(1.5, t.strong),
                egui::StrokeKind::Outside,
            );
        }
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
            std::array::from_fn(|n| self.has_session(n)),
            ui.available_width() - reserve,
        );
        if let Some(tool) = rail.selected {
            self.switch(tool);
        }
        self.store.plus = Some(rail.plus);
        if rail.open_store {
            self.store.selected = None;
            self.store.confirm = None;
            self.store.page = crate::modules::Page::Editors;
            self.store.message.clear();
            self.dialog = Some(Dialog::Store);
        }
        self.toolbar = Some(rail);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button(ui, t, "Export", Some(Icon::Export), Kind::Primary).clicked()
                && self.check_drafts(false)
            {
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
                if self.store.first_run {
                    "Hide tool suggestions"
                } else if self.side {
                    "Hide agent panel"
                } else {
                    "Show agent panel"
                },
            ) {
                self.show_panel(!self.side);
            }
            if glyph(
                ui,
                t,
                Icon::Settings,
                "Appearance · Themes, panels and speech",
            ) {
                self.dialog = Some(Dialog::Appearance);
            }
            divider(ui, t);
            let choose = format!("Choose an agent · {agent}");
            if named_button(
                ui,
                t,
                if show_name { &agent } else { "" },
                Some(Icon::Agent),
                Kind::Ghost,
                &choose,
            )
            .on_hover_text(choose)
            .clicked()
            {
                self.dialog = Some(Dialog::Agents);
            }
        });
    }
    fn studio_steps(&mut self, ui: &mut Ui) {
        let t = self.t;
        // Review and Export become accessible together. A new preview still
        // needs a review, and a changed brief invalidates older checkpoints.
        let ready = std::array::from_fn::<_, 5, _>(|i| self.can_step(i));
        let finished = self.report.is_some() && ready[4];
        let done = [
            ready[1],
            ready[2],
            ready[3],
            self.step == 4 || finished,
            finished,
        ];
        let stages = std::array::from_fn(|i| {
            if !ready[i] {
                Stage::Upcoming
            } else if done[i] {
                Stage::Complete
            } else {
                Stage::Ready
            }
        });
        let shadow = ui.visuals().window_shadow;
        let flow = workflow(ui, t, self.step, stages, |response, step| {
            let (heading_text, copy, title, target) = if self.busy.is_some() {
                (
                    "One task is still running",
                    "Finish the current task or stop it in the agent panel.",
                    "Got it",
                    None,
                )
            } else if !ready[1] {
                (
                    "Start with footage",
                    "Drop in your clips or try the full workflow with a sample project.",
                    "Use sample project",
                    None,
                )
            } else if !ready[2] {
                (
                    "Plan your versions",
                    if self.revised_brief() {
                        "Your brief has changed. Plan new versions or restore your previous brief."
                    } else {
                        "Set your goal and length in Brief, then choose Plan versions."
                    },
                    "Go to Brief",
                    Some(1),
                )
            } else {
                (
                    "Approve a storyboard",
                    "Check the storyboards in Versions, then choose Approve and preview.",
                    "Go to Versions",
                    Some(2),
                )
            };
            egui::Popup::from_toggle_button_response(response)
                .align(egui::RectAlign::BOTTOM)
                .layout(Layout::top_down(Align::Min))
                .frame(card(t, 17).shadow(shadow))
                .width(252.)
                .gap(8.)
                .show(|ui| {
                    ui.set_width(252.);
                    ui.label(label(
                        format!("Step {}  ·  {}", step + 1, STEPS[step]),
                        12.,
                        t.strong,
                    ));
                    ui.label(heading(heading_text, 15., t.text));
                    ui.add(egui::Label::new(label(copy, 13.5, t.muted)).wrap());
                    ui.add_space(6.);
                    let glyph = if target.is_some() {
                        Icon::Arrow
                    } else if self.busy.is_none() {
                        Icon::Play
                    } else {
                        Icon::Check
                    };
                    if button(ui, t, title, Some(glyph), Kind::Primary).clicked() {
                        ui.close();
                        if let Some(target) = target {
                            self.step = target;
                        } else if self.busy.is_none() {
                            self.import(vec![project::demo()]);
                        }
                    }
                });
        });
        if let Some(step) = flow.selected {
            self.step = step;
        }
        self.workflow = Some(flow);
    }
    fn context(&mut self, ui: &mut Ui) {
        let t = self.t;
        if self.persona == 0 {
            self.studio_steps(ui);
        } else {
            self.workflow = None;
            let pos = self.persona;
            let full = self.full_editor();
            let enabled = self.project.is_some();
            let actions = CONTEXT[pos];
            let mut command = None;
            Frame::NONE
                .corner_radius(24)
                .fill(t.rail)
                .stroke(Stroke::new(1., t.rail_edge))
                .inner_margin(Margin::symmetric(4, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.;
                        for (i, &s) in actions.iter().enumerate() {
                            if button(
                                ui,
                                t,
                                s,
                                (i == 0).then_some(Icon::persona(pos)),
                                if i == 0 { Kind::Active } else { Kind::Ghost },
                            )
                            .clicked()
                            {
                                command = Some(i);
                            }
                        }
                    });
                });
            if let Some(i) = command
                && !self.quick_action(pos, i)
            {
                self.editor_action(pos, i);
            }
            if enabled && self.persona == pos {
                let (text, tip) = if full {
                    (
                        "Quick tools",
                        "Use the in-window tools and keep your full editor session available",
                    )
                } else {
                    (
                        "Full editor",
                        "Open the professional editor in this pane. Save there before switching documents.",
                    )
                };
                if ui
                    .add_enabled_ui(full || self.busy.is_none(), |ui| {
                        button(ui, t, text, Some(Icon::Panel), Kind::Secondary)
                            .on_hover_text(tip)
                            .clicked()
                    })
                    .inner
                {
                    if full {
                        self.use_quick_tools();
                    } else {
                        self.open_editor();
                    }
                }
            }
            if full && self.persona == pos {
                self.editor_publication(ui);
            }
            if self.persona == pos
                && self.has_session(pos)
                && ui
                    .add_enabled_ui(self.busy.is_none(), |ui| {
                        let caption = if ui.available_width() > 360. {
                            "Close session"
                        } else {
                            ""
                        };
                        named_button(
                            ui,
                            t,
                            caption,
                            Some(Icon::Close),
                            Kind::Ghost,
                            "Close session",
                        )
                        .on_hover_text("Close the full editor and free its memory")
                        .clicked()
                    })
                    .inner
            {
                self.dialog = Some(Dialog::EndEditor {
                    tab: pos,
                    replace: false,
                });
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
                self.preferences.layout(self.pro, self.side);
                if !pro {
                    self.live = false;
                    self.use_quick_tools();
                    self.switch(0);
                }
            }
            if let Some(p) = &self.project
                && ui.available_width() > 145.
            {
                ui.add_space(10.);
                let name = &p.settings.name;
                if ui
                    .add_enabled(
                        self.busy.is_none(),
                        egui::Button::new(label(format!("{name}  ▾"), 12.5, t.muted))
                            .truncate()
                            .corner_radius(15)
                            .fill(t.card),
                    )
                    .accessible_name(format!("Projects · {name}"))
                    .on_hover_text("Open a recent project or show this project’s folder")
                    .clicked()
                {
                    self.dialog = Some(Dialog::Projects);
                }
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
                    self.show_panel(false);
                }
                if self.pro
                    && ui
                        .add_enabled(
                            self.project.is_some(),
                            egui::Checkbox::new(&mut self.live, "Live"),
                        )
                        .on_disabled_hover_text("Open a project to follow edits in Video")
                        .on_hover_text("Follow edits in the full Video editor")
                        .changed()
                {
                    if self.live {
                        self.switch(1);
                        if self.persona == 1 {
                            self.open_editor();
                        } else {
                            self.live = false;
                        }
                    } else if self.editors.full == Some(1) {
                        self.editors.full = None;
                    }
                }
            });
        });
        line(ui, t);
        ui.add_space(7.);
        let busy = self.busy.is_some();
        let can_note = !busy
            && self.approved
            && !self.revised_brief()
            && !self.full_editor()
            && matches!(self.persona, 1..=4)
            && self.selected < self.plans.len();
        let bottom = if busy {
            156.
        } else if can_note {
            226.
        } else {
            112.
        };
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
        if can_note {
            self.moment_note(ui);
        } else if let Some((reason, tx)) = self.approval.clone() {
            ui.label(label(reason, 13., t.warning));
            ui.horizontal(|ui| {
                for (text, val) in [("Allow once", true), ("Decline", false)] {
                    if choice(ui, t, text, false) {
                        let _ = tx.send(val);
                        self.approval = None;
                    }
                }
            });
        } else if matches!(self.busy, Some(Busy::Install | Busy::Editor)) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(label(
                    if self.progress.0.is_empty() {
                        "Updating modules…"
                    } else {
                        &self.progress.0
                    },
                    13.,
                    t.muted,
                ));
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
            Dialog::Pending(_) => "Keep your changes?",
            Dialog::LeaveEditors { quit: false } => "Switch projects?",
            Dialog::LeaveEditors { quit: true } => "Close open editors?",
            Dialog::EndEditor { replace: true, .. } => "Open a different document?",
            Dialog::EndEditor { replace: false, .. } => "Close the full editor?",
            Dialog::Cuts => "Choose a version",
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
            Dialog::Exports => "Finished cuts",
            Dialog::Brand => "Brand kit",
            Dialog::Styles => "Style library",
            Dialog::Script => "Script",
            Dialog::Library => "My templates",
            Dialog::Save => "Name your preset",
            Dialog::Hooks => "Hook lab",
            Dialog::Mix => "Mix and match",
            Dialog::History => "Edit history",
            Dialog::Appearance => "Appearance",
            Dialog::Speech => "Transcription",
            Dialog::Projects => "Projects",
            Dialog::Store => "Modules",
            Dialog::Needs => "Editors needed for this project",
            Dialog::Agents => "Choose an agent",
            Dialog::About => "About",
        };
        let width = match dialog {
            Dialog::Appearance => 577.,
            Dialog::Exports => 844.,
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
            Dialog::Pending(pending) => self.pending_dialog(ui, pending),
            Dialog::LeaveEditors { quit } => self.leave_editors_dialog(ui, quit),
            Dialog::EndEditor { tab, replace } => self.end_editor_dialog(ui, tab, replace),
            Dialog::Cuts => self.cuts_dialog(ui),
            Dialog::Documents => self.documents_dialog(ui),
            Dialog::Sound => self.sound_dialog(ui),
            Dialog::ChangeDocument { tab, index } => self.change_document_dialog(ui, tab, index),
            Dialog::Narration => self.narration_dialog(ui),
            Dialog::Exports => self.exports_dialog(ui),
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
                if ghost(ui, t, "Updates") {
                    self.store.page = crate::modules::Page::Updates;
                    self.store.confirm = None;
                    self.store.message.clear();
                    self.dialog = Some(Dialog::Store);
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
            Dialog::Speech => self.speech_dialog(ui),
            Dialog::Projects => self.projects_dialog(ui),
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
        if self.full_editor() && self.native_editor(ui) {
            return;
        }
        if self.project.is_some() {
            self.workspace(ui);
            return;
        }
        let t = self.t;
        let n = self.persona;
        let area = ui.max_rect();
        let layout = Rect::from_center_size(
            area.center(),
            vec2(
                (area.width() - 54.).min(690.),
                (area.height() - 42.).min(430.),
            ),
        );
        let painter = ui.painter();
        painter.rect(
            layout,
            28,
            t.panel,
            Stroke::new(1., t.edge),
            egui::StrokeKind::Inside,
        );
        let c = layout.center();
        tool_art(painter, c - vec2(0., 97.), t, n);
        painter.text(
            c - vec2(0., 2.),
            Align2::CENTER_CENTER,
            crate::workspace::TITLES[n],
            bold(25.),
            t.text,
        );
        let help = [
            "",
            "Trim shots, reorder scenes and adjust captions on your timeline.",
            "Give a scene a title, time a callout or make a lower third.",
            "Pick a frame, write a headline and save an editable cover.",
            "Balance the dialogue, lower music under speech and add effects.",
            "Layer and color shapes, then use your artwork in a brand kit.",
            "Set two keyframes and turn your artwork into a moving scene.",
        ][n];
        painter.text(
            c + vec2(0., 34.),
            Align2::CENTER_CENTER,
            help,
            regular(14.),
            t.muted,
        );
        painter.text(
            c + vec2(0., 60.),
            Align2::CENTER_CENTER,
            "Drop files here, open a project or explore the sample.",
            regular(13.),
            t.dim,
        );
        let mut tools = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_center_size(c + vec2(0., 109.), vec2(407., 38.)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        if button(
            &mut tools,
            t,
            "Choose files",
            Some(Icon::File),
            Kind::Primary,
        )
        .clicked()
        {
            self.bus.pick(crate::worker::Picker::Files);
        }
        if button(
            &mut tools,
            t,
            "Open project",
            Some(Icon::Folder),
            Kind::Secondary,
        )
        .clicked()
        {
            self.bus.pick(crate::worker::Picker::Open);
        }
        if button(&mut tools, t, "Try demo", Some(Icon::Play), Kind::Secondary).clicked() {
            self.import(vec![project::demo()]);
        }
        ui.add_space((area.height() * 0.5 + 141.).max(0.));
        ui.vertical_centered(|ui| {
            if ghost(ui, t, "Go to Studio") {
                self.switch(0);
            }
        });
    }
}
