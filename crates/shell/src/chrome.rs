use crate::{
    app::{Busy, Dialog, Studio},
    worker::Message,
};
use egui::{
    Align, CentralPanel, Frame, Layout, Margin, Modal, Panel, Rect, ScrollArea, Sense, Stroke, Ui,
    vec2,
};
use ui_kit::*;
fn strip(t: Palette, pad: i8) -> Frame {
    Frame::NONE
        .fill(t.panel)
        .inner_margin(Margin::symmetric(pad, 0))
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
            .show_separator_line(false)
            .exact_size(TOP_BAR)
            .frame(strip(t, 12))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| self.topbar(ui));
                let r = ui.max_rect();
                ui.painter()
                    .hline(r.x_range(), r.bottom() - 0.5, t.divider(ui));
            });
        Panel::top("context")
            .show_separator_line(false)
            .exact_size(CONTEXT_BAR)
            .frame(strip(t, 12).fill(t.rail))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| self.context(ui));
            });
        Panel::bottom("status")
            .show_separator_line(false)
            .exact_size(STATUS_BAR)
            .frame(strip(t, 8).fill(t.rail))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| self.status_bar(ui));
            });
        if !self.side
            || self.persona != 0
            || self.project.is_some()
            || self.busy.is_some()
            || self.dialog.is_some()
        {
            self.store.first_run = false;
        }
        self.docked_panels(ui);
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
                .frame(card(t, 12).corner_radius(6).shadow(shadow))
                .width(252.)
                .gap(8.)
                .show(|ui| {
                    ui.set_width(252.);
                    ui.label(label(
                        format!("Step {}  ·  {}", step + 1, STEPS[step]),
                        12.,
                        t.strong,
                    ));
                    ui.label(heading(heading_text, 14., t.text));
                    ui.add(egui::Label::new(label(copy, 13., t.muted)).wrap());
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
                .inner_margin(Margin::symmetric(0, 0))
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
                        "Adjust the cut without losing your place in the editor",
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
            if self.persona == 1
                && self
                    .editors
                    .tabs
                    .get(&1)
                    .is_some_and(|e| e.launch.document.is_some())
                && ui
                    .add_enabled_ui(self.busy.is_none(), |ui| {
                        button(ui, t, "Revert", None, Kind::Ghost)
                            .on_hover_text("Return to the last saved timeline")
                            .clicked()
                    })
                    .inner
            {
                self.dialog = Some(Dialog::Revert);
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
            self.set_mode(pro);
        });
    }
    pub(crate) fn assistant(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal(|ui| {
            ui.label(heading("Current task", 12., t.dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.busy.is_none() && self.chat.has_chat() && button(ui, t, "Clear chat", None, Kind::Ghost)
                    .on_hover_text("Forget this conversation. Saved edits and project history stay in place.").clicked() {
                    self.chat.clear();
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
        let bottom = if self.approval.is_some() {
            334.
        } else if busy {
            256.
        } else if can_note {
            290.
        } else {
            189.
        };
        let feed_height = (ui.available_height() - bottom).max(52.);
        ScrollArea::vertical()
            .id_salt("notes")
            .stick_to_bottom(!self.notes.is_empty())
            .max_height(feed_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.notes.is_empty() {
                    ui.label(heading("Ready when you are",14.,t.text));
                    ui.label(label("Choose footage or try the sample. You can change the story before rendering.",13.,t.muted));
                    ui.add_space(8.);
                    if button(ui,t,"Choose files",Some(Icon::File),Kind::Secondary).clicked(){
                        self.bus.pick(crate::worker::Picker::Files);
                    }
                    if button(ui,t,"Open project",Some(Icon::Folder),Kind::Ghost).clicked(){
                        self.dialog=Some(Dialog::Projects);
                    }
                }
                self.conversation_log(ui);
            });
        if can_note {
            self.moment_note(ui);
        } else if let Some((reason, tx)) = self.approval.clone() {
            line(ui, t);
            ui.label(heading("Review change", 12., t.warning));
            ScrollArea::vertical()
                .id_salt("proposed action")
                .max_height(76.)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(label(reason, 13., t.text)).wrap());
                });
            ui.horizontal(|ui| {
                for (text, val) in [("Allow once", true), ("Decline", false)] {
                    if button(
                        ui,
                        t,
                        text,
                        None,
                        if val { Kind::Primary } else { Kind::Ghost },
                    )
                    .clicked()
                    {
                        let _ = tx.send(val);
                        self.approval = None;
                    }
                }
                if button(ui, t, "Stop", None, Kind::Ghost)
                    .on_hover_text("Stop this request without approving the change")
                    .clicked()
                {
                    self.stop();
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
            ui.add(egui::Label::new(label(&self.progress.0, 12., t.muted)).wrap());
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
        ui.add_space((ui.available_height() - 174.).max(1.));
        line(ui, t);
        self.composer(ui);
    }
    fn dialogs(&mut self, ui: &mut Ui) {
        let Some(dialog) = self.dialog else {
            if let Some(Some(id)) = self.previous_focus.take() {
                ui.memory_mut(|m| m.request_focus(id));
            }
            return;
        };
        self.previous_focus
            .get_or_insert_with(|| ui.memory(|m| m.focused()));
        let mut open = true;
        let t = self.t;
        let name = match dialog {
            Dialog::Pending(_) => "Keep your changes?",
            Dialog::Checking => "Checking documents",
            Dialog::Unsaved(_) => "Unsaved changes",
            Dialog::Revert => "Revert timeline?",
            Dialog::Cuts => "Choose a version",
            Dialog::Documents => match self.persona {
                1 => "Choose a timeline",
                2 => "Choose a composition",
                3 => "Choose a cover",
                4 => "Choose a mix",
                _ => "Choose a document",
            },
            Dialog::Sound => "Music under dialogue",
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
            Dialog::Shortcuts => "Keyboard shortcuts",
            Dialog::Speech => "Transcription",
            Dialog::Projects => "Projects",
            Dialog::Store => "Modules",
            Dialog::Needs => "Editors needed for this project",
            Dialog::Agents => "Choose an agent",
            Dialog::About => "About",
        };
        let width = match dialog {
            Dialog::Shortcuts => 592.,
            Dialog::Appearance => 577.,
            Dialog::Exports => 844.,
            Dialog::Store => 706.,
            Dialog::Hooks | Dialog::Styles => 604.,
            Dialog::Brand | Dialog::History | Dialog::Narration => 678.,
            _ => 480.,
        };
        let frame = Frame::window(ui.style())
            .corner_radius(10)
            .shadow(t.overlay_shadow())
            .fill(t.panel)
            .stroke(Stroke::new(1., t.edge))
            .inner_margin(16);
        let height = ui.ctx().content_rect().height();
        let id = egui::Id::unique(("dialog", name));
        let modal = Modal::new(id)
            .area(
                Modal::default_area(id)
                    .fade_in(dialog != Dialog::Checking && !t.reduced_motion)
                    .default_size(vec2(width + 42., height - 24.)),
            )
            .backdrop_color(egui::Color32::from_black_alpha(102))
            .frame(frame)
            .show(ui.ctx(), |ui| {
                ui.set_width(width);
                // A temporary progress indicator can shrink a modal. Always
                // let the next page grow back to the current viewport.
                ui.set_max_height(height - 64.);
                ui.horizontal(|ui| {
                    ui.label(heading(name, 16., t.text));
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
            Dialog::Shortcuts => self.shortcuts_dialog(ui),
            Dialog::Checking => self.check_document_dialog(ui),
            Dialog::Unsaved(tab) => self.unsaved_dialog(ui, tab),
            Dialog::Revert => self.revert_dialog(ui),
            Dialog::Cuts => self.cuts_dialog(ui),
            Dialog::Documents => self.documents_dialog(ui),
            Dialog::Sound => self.sound_dialog(ui),
            Dialog::Narration => self.narration_dialog(ui),
            Dialog::Exports => self.exports_dialog(ui),
            Dialog::About => {
                let t = self.t;
                ui.label(heading(&project::BRAND.name, 16., t.text));
                ui.label(label(
                    format!("Version {}", env!("CARGO_PKG_VERSION")),
                    13.,
                    t.dim,
                ));
                ui.label("Built on open-source FilmCraft, EffectCraft, PhotoCraft, SoundCraft, VectorCraft and AniCraft (MIT/Apache-2.0).");
                ui.label(label(
                    "Inter and Noto Sans Devanagari (OFL). Lucide icons (ISC and MIT).",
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
    fn agent_row(&mut self, ui: &mut Ui, agent: &acp_client::Detected) {
        use crate::chat::AdapterStatus;
        let t = self.t;
        let id = agent.id.as_str();
        let name = match id {
            "codex" => "Codex",
            "claude" => "Claude Code",
            _ => agent.adapter.as_ref().map_or(id, |a| a.name.as_str()),
        };
        let checking = matches!(self.agent_checks.get(id), Some(AdapterStatus::Checking(_)));
        let chosen = self.agent == id && self.agent_ready();
        let label_text = match (agent.adapter.is_some(), chosen) {
            (false, _) => "Get adapter",
            (true, true) => "Selected",
            (true, false) => "Select",
        };
        ui.push_id(("agent",id), |ui| {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 246.).max(74.);
                ui.allocate_ui(vec2(width,26.),|ui| {
                    ui.add(egui::Label::new(heading(name,13.,t.text)).truncate()).on_hover_text(name);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if choice(ui,t,label_text,self.agent==id) {
                        if agent.adapter.is_some() {
                            self.choose_agent(id.to_string());
                        } else {
                            let id = id.to_string();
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
                    if agent.adapter.is_some() && button(ui,t,if checking { "Cancel check" } else { "Check connection" },None,Kind::Ghost)
                        .on_hover_text("Start the adapter in an empty folder and check its CLI sign-in. No project or prompt is sent.").clicked() {
                        self.check_adapter(agent.clone());
                    }
                });
            });
            match self.agent_checks.get(id) {
                Some(AdapterStatus::Checking(_)) => {
                    ui.horizontal(|ui| { ui.add(egui::Spinner::new().size(14.)); ui.label(label("Checking ACP and sign-in…",12.,t.muted)); });
                }
                Some(AdapterStatus::Failed) => {
                    ui.label(label("The adapter didn’t respond. Reinstall it or check its runtime, then try again.",12.,t.warning));
                }
                Some(AdapterStatus::Connected(info)) => {
                    let version = info.version.as_ref().map(|v|format!("  ·  Adapter {v}")).unwrap_or_default();
                    let (status,color) = match info.signed_in {
                        Some(true) => ("CLI signed in", t.complete),
                        Some(false) => ("Sign in required", t.warning),
                        None => ("Adapter connected", t.strong),
                    };
                    ui.label(label(format!("ACP v{}{version}  ·  {status}",info.protocol),12.,color));
                    if info.signed_in==Some(false) && let Some(command) = acp_client::login_command(id) {
                        ui.horizontal(|ui| {
                            ui.label(label(format!("Run {command} in a terminal."),12.,t.muted));
                            if button(ui,t,"Copy command",None,Kind::Ghost).clicked() {
                                ui.ctx().copy_text(command.into());
                                self.status = "Copied the sign-in command. Run it in a terminal, then check again.".into();
                            }
                        });
                    }
                }
                None => {}
            }
        });
    }

    fn agents_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(label("Footage stays on this computer. An external agent can send your messages, transcripts and tool results to its provider. Choose an agent you trust.", 13., t.muted));
        if self.busy == Some(Busy::Install) {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.));
                ui.label(label("Installing the adapter…", 13., t.muted));
            });
            return;
        }
        if self.busy.is_some() {
            ui.label(label(
                "Finish or stop the current task before switching agents.",
                13.,
                t.warning,
            ));
            return;
        }
        if choice(ui, t, crate::chat::OFFLINE, self.agent == "rules") {
            self.choose_agent("rules".into());
        }
        ui.label(label(
            "Use built-in editing rules without chat or a sign-in.",
            12.,
            t.dim,
        ));
        ui.add_space(6.);
        line(ui, t);
        ui.label(heading("On this computer", 14., t.text));
        if !self.agents.iter().any(|a| a.adapter.is_some()) {
            ui.label(label("Choose Add agent to install an ACP adapter. Sign in through its CLI, then select the agent here.",13.,t.muted));
        }
        for detected in self.agents.clone() {
            self.agent_row(ui, &detected);
        }
        ui.add_space(4.);
        line(ui, t);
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
                    self.switch_document(2, Some(index));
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
        let center = area.center();
        let content = Rect::from_center_size(center, vec2((area.width() - 48.).min(464.), 196.));
        let mut pane = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut pane;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(24., 24.), Sense::hover());
            icon(ui.painter(), r.center(), 20., Icon::persona(n), t.accent);
            ui.label(heading(crate::workspace::TITLES[n], 16., t.text));
        });
        line(ui, t);
        let help = [
            "",
            "Trim shots, reorder scenes and adjust captions on your timeline.",
            "Give a scene a title, time a callout or make a lower third.",
            "Pick a frame, write a headline and save an editable cover.",
            "Balance the dialogue, lower music under speech and add effects.",
            "Layer and color shapes, then use your artwork in a brand kit.",
            "Set two keyframes and turn your artwork into a moving scene.",
        ][n];
        ui.label(label(help, 13., t.text));
        ui.label(label(
            "Drop files here, open a project or explore the sample.",
            13.,
            t.dim,
        ));
        ui.add_space(8.);
        ui.horizontal(|tools| {
            if button(tools, t, "Choose files", Some(Icon::File), Kind::Primary).clicked() {
                self.bus.pick(crate::worker::Picker::Files);
            }
            if button(
                tools,
                t,
                "Open project",
                Some(Icon::Folder),
                Kind::Secondary,
            )
            .clicked()
            {
                self.bus.pick(crate::worker::Picker::Open);
            }
            if button(tools, t, "Try demo", Some(Icon::Play), Kind::Secondary).clicked() {
                self.import(vec![project::demo()]);
            }
        });
        ui.horizontal(|ui| {
            if ghost(ui, t, "Go to Studio") {
                self.switch(0);
            }
        });
    }
}
