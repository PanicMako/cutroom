//! One project-scoped conversation shared by all personas. Only user and
//! assistant text is forwarded to follow-up turns. No raw tool arguments,
//! control secrets or provider diagnostics enter the feed.
use crate::{
    app::{Busy, Dialog, Studio},
    worker::{self, Message},
};
use acp_client::{Detected, Manager};
use anyhow::{Result, ensure};
use egui::{Align, Frame, Key, Layout, Margin, ScrollArea, Stroke, TextEdit, Ui, vec2};
use mcp_hub::{Chat, LinkedEditor};
use media_brain::Index;
use planner::{Brief, EditPlan, Inputs};
use project::Project;
use std::sync::Arc;
use ui_kit::*;

pub const OFFLINE: &str = "Offline auto-edit (no AI)";

pub enum AdapterStatus {
    Checking(acp_client::Stop),
    Connected(acp_client::Connection),
    Failed,
}

#[derive(Default)]
pub struct Conversation {
    draft: String,
    entries: Vec<Entry>,
    streaming: bool,
    composing: bool,
    focus_draft: bool,
    approved: bool,
}
enum Entry {
    Status(String),
    TaskReply(String),
    Question(String),
    Reply(String),
    Tool(String, Option<bool>),
    Interrupted(String, bool),
}

/// Some adapters send startup diagnostics as ordinary assistant chunks.
/// Recognize only the complete notice, so no subsequent answer or other
/// warning disappears. Reassemble split packets before matching.
fn message_parts(message: &str) -> (Option<&'static str>, &str) {
    let text = message.trim_start();
    let (line, answer) = text.split_once('\n').unwrap_or((text, ""));
    let line = line.trim_end();
    let notice = if line.starts_with("Warning: Model metadata for ")
        && line.contains("not found. Defaulting to fallback metadata")
        && line.ends_with("cause issues.")
    {
        "Codex couldn’t load the model details. Check the selected model if results look wrong."
    } else if line.starts_with("> **Warning:** Auto mode can't check actions in this session.")
        && line.contains("Actions that need the check now ask for your approval.")
        && line.ends_with("#feature-pass-through")
    {
        "Claude can’t check actions automatically on this connection. Review each approval request."
    } else {
        return (None, message);
    };
    (Some(notice), answer.trim_start())
}

impl Conversation {
    /// egui's consume_key also matches Shift and Alt. Consume only an
    /// unmodified press, leaving multiline input and IME commits to TextEdit.
    fn enter(&mut self, events: &mut Vec<egui::Event>) -> bool {
        let mut submit = false;
        let mut ime = self.composing;
        events.retain(|event| {
            match event {
                egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
                    self.composing = !text.is_empty();
                    ime = true;
                }
                egui::Event::Ime(_) => {
                    self.composing = false;
                    ime = true;
                }
                egui::Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } if modifiers.is_none() && !ime => {
                    submit |= !*repeat;
                    return false;
                }
                _ => {}
            }
            true
        });
        submit
    }
    fn push(&mut self, entry: Entry) {
        if self.entries.len() >= 120 {
            self.entries.remove(0);
        }
        self.entries.push(entry);
    }
    fn history(&self) -> Vec<(String, String)> {
        let mut messages = Vec::new();
        let mut turn = 0;
        for entry in &self.entries {
            match entry {
                Entry::Question(s) => {
                    turn = messages.len();
                    messages.push(("user".into(), s.clone()));
                }
                Entry::Reply(s) => {
                    let (_, answer) = message_parts(s);
                    if !answer.is_empty() {
                        messages.push(("assistant".into(), answer.to_owned()));
                    }
                }
                // Keep the transcript visible without asking a later session
                // to finish a cancelled instruction or rely on a partial reply.
                Entry::Interrupted(..) => messages.truncate(turn),
                Entry::Status(_) | Entry::TaskReply(_) | Entry::Tool(..) => {}
            }
        }
        messages
    }
    pub fn approved(&mut self) {
        self.approved = true;
    }
    pub fn interrupt(&mut self, guidance: &str) {
        let approved = self.approved;
        self.finish();
        self.push(Entry::Interrupted(guidance.into(), approved));
    }
    fn interrupted_request(&self, at: usize) -> Option<&str> {
        if !matches!(self.entries.get(at), Some(Entry::Interrupted(..))) {
            return None;
        }
        self.entries[..at].iter().rev().find_map(|entry| {
            if let Entry::Question(text) = entry {
                Some(text.as_str())
            } else {
                None
            }
        })
    }
    fn edit_request(&mut self, at: usize) -> bool {
        if !self.draft.is_empty() {
            return false;
        }
        let Some(request) = self.interrupted_request(at) else {
            return false;
        };
        self.draft = request.to_owned();
        self.focus_draft = true;
        true
    }
    pub fn note(&mut self, text: &str) {
        self.streaming = false;
        self.push(Entry::Status(text.into()));
    }
    pub fn has_chat(&self) -> bool {
        self.entries.iter().any(|e| matches!(e, Entry::Question(_)))
    }
    pub fn clear(&mut self) {
        self.streaming = false;
        self.approved = false;
        self.entries
            .retain(|item| matches!(item, Entry::Status(_) | Entry::TaskReply(_)));
    }
    pub fn finish(&mut self) {
        self.streaming = false;
        self.approved = false;
        for entry in &mut self.entries {
            if let Entry::Tool(_, status @ None) = entry {
                *status = Some(false);
            }
        }
    }
    pub fn stream(&mut self, text: &str, chat: bool) {
        if text.is_empty() {
            return;
        }
        let continuing = matches!(
            (chat, self.entries.last()),
            (true, Some(Entry::Reply(_))) | (false, Some(Entry::TaskReply(_)))
        );
        if !self.streaming || !continuing {
            self.push(if chat {
                Entry::Reply(String::new())
            } else {
                Entry::TaskReply(String::new())
            });
            self.streaming = true;
        }
        if let Some(Entry::Reply(reply) | Entry::TaskReply(reply)) = self.entries.last_mut()
            && reply.len() < 32000
        {
            reply.extend(text.chars().take(32000 - reply.len()));
        }
    }
    pub fn tool(&mut self, name: &str, status: Option<bool>) {
        if status.is_some()
            && let Some(Entry::Tool(_, s)) = self
                .entries
                .iter_mut()
                .find(|e| matches!(e,Entry::Tool(n,None) if n==name))
        {
            *s = status;
        } else {
            self.streaming = false;
            self.push(Entry::Tool(name.into(), status));
        }
    }
    #[cfg(feature = "gpu-tests")]
    pub fn tool_states(&self) -> Vec<(&str, Option<bool>)> {
        self.entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Tool(name, status) => Some((name.as_str(), *status)),
                _ => None,
            })
            .collect()
    }
    fn log(&mut self, ui: &mut Ui, t: Palette, busy: bool) {
        let mut edit = None;
        for (i, item) in self.entries.iter().enumerate() {
            match item {
                Entry::Interrupted(message, approved) => {
                    ui.add_space(4.);
                    ui.horizontal_top(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18., 18.), egui::Sense::hover());
                        icon(ui.painter(), r.center(), 14., Icon::Alert, t.warning);
                        ui.vertical(|ui| {
                            ui.add(egui::Label::new(label(message, 13., t.text)).wrap());
                            if *approved {
                                ui.add(egui::Label::new(label("You approved an edit. Check the result before trying again.", 12., t.muted)).wrap());
                            }
                            if self.interrupted_request(i).is_some() && ui.add_enabled_ui(!busy && self.draft.is_empty(), |ui| {
                                button(ui, t, "Edit request", Some(Icon::Type), Kind::Secondary)
                                    .on_hover_text("Put this request back in the message box without sending it")
                                    .on_disabled_hover_text("Finish the current request or clear the message box first")
                                    .clicked()
                            }).inner {
                                edit = Some(i);
                            }
                        });
                    });
                }
                Entry::Status(note) => {
                    let latest = i + 1 == self.entries.len();
                    ui.horizontal_top(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18., 18.), egui::Sense::hover());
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
                Entry::Question(s) => {
                    ui.add_space(6.);
                    ui.label(heading("You", 12., t.accent));
                    ui.add(
                        egui::Label::new(label(s, 13., t.text))
                            .wrap()
                            .selectable(true),
                    );
                }
                Entry::Reply(s) | Entry::TaskReply(s) => {
                    let (notice, answer) = message_parts(s);
                    if let Some(text) = notice {
                        ui.horizontal_top(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(vec2(18., 18.), egui::Sense::hover());
                            icon(ui.painter(), r.center(), 14., Icon::Alert, t.warning);
                            ui.add(egui::Label::new(label(text, 12., t.muted)).wrap());
                        });
                        ui.add_space(4.);
                    }
                    if answer.trim().is_empty() {
                        continue;
                    }
                    ui.add_space(4.);
                    ui.label(heading("Agent", 12., t.muted));
                    ui.add(
                        egui::Label::new(label(answer.trim(), 13., t.text))
                            .wrap()
                            .selectable(true),
                    );
                }
                Entry::Tool(name, status) => {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16., 16.), egui::Sense::hover());
                        match status {
                            None => {
                                ui.put(r, egui::Spinner::new().size(12.).color(t.accent));
                            }
                            Some(true) => {
                                icon(ui.painter(), r.center(), 14., Icon::Check, t.complete)
                            }
                            Some(false) => {
                                icon(ui.painter(), r.center(), 14., Icon::Alert, t.warning)
                            }
                        }
                        ui.add(egui::Label::new(label(tool_label(name), 12., t.muted)).truncate())
                            .on_hover_text(name);
                    });
                }
            }
        }
        if let Some(at) = edit {
            self.edit_request(at);
        }
    }
}

fn tool_label(name: &str) -> &'static str {
    match name {
        "summary" => "Check indexed media",
        "get_brief" => "Read the brief",
        "authoring_guide" | "script_coverage" => "Match recorded takes",
        "get_plan" => "Read the storyboard",
        "validate_plan" => "Check timing and sources",
        "write_plan" => "Save the storyboard",
        "add_comment" => "Add a review note",
        "resolve_comment" => "Apply the review note",
        "video.timeline" => "Inspect the timeline",
        "video.trim" => "Trim the clip",
        "video.move" => "Move the clip",
        "video.color" => "Apply the color look",
        "video.transition" => "Add a dissolve",
        "video.level" | "sound.level" => "Set audio level",
        "motion.title" => "Add a title layer",
        "photo.cover" => "Edit a cover",
        "undo" => "Undo an edit",
        "redo" => "Redo an edit",
        "mix_versions" => "Combine versions",
        "get_history" => "Review project history",
        "list_plans" => "Check the versions",
        "get_transcript" | "search" => "Search recorded words",
        _ if name.ends_with(".open") => "Open a linked document",
        _ if name.ends_with(".inspect") => "Read editor details",
        _ => "Check project details",
    }
}

fn selected(agents: &[Detected], preference: &str) -> String {
    if preference == "rules" {
        return preference.into();
    }
    let usable = |d: &&Detected| d.adapter.is_some();
    agents
        .iter()
        .filter(usable)
        .find(|d| d.id == preference)
        .or_else(|| agents.iter().find(usable))
        .map_or_else(|| "auto".into(), |d| d.id.clone())
}

struct ChatTurn {
    project: Project,
    brief: Brief,
    existing: Vec<EditPlan>,
    manager: Manager,
    agent_id: String,
    question: String,
    prior: Vec<(String, String)>,
    workspace: &'static str,
    selected: Option<String>,
    playhead_s: f64,
    editors: Vec<LinkedEditor>,
    unavailable: Vec<craft_adapter::App>,
}

impl ChatTurn {
    fn run(mut self, bus: &worker::Bus) -> Result<()> {
        let agent = worker::resolve_agent(&self.agent_id)?;
        let library = Index::open(&self.project.root)?.load()?;
        if !self.existing.is_empty() {
            ensure!(
                Inputs::current(&self.project, &library)?,
                "Refresh the project before editing."
            );
        }
        let index = self.project.history()?.len();
        let events = bus.clone();
        let reply = mcp_hub::run_chat(
            &self.manager,
            Chat {
                project: &self.project,
                draft_brief: self.existing.is_empty().then_some(&self.brief),
                agent: &agent,
                binary: &mcp_hub::sibling("cutroom-mcp")?,
                message: &self.question,
                previous: &self.prior,
                workspace: self.workspace,
                selected: self.selected.as_deref(),
                playhead_s: self.playhead_s,
                unavailable: &self.unavailable,
                editors: &self.editors,
                activity: Some(Arc::new(move |name, status| {
                    events.send(Message::ChatTool(name, status))
                })),
            },
            bus.approvals(&self.manager),
            |event| {
                bus.send(Message::Agent(event));
                false
            },
        );
        // Refresh approved writes even after cancellation or a provider failure.
        let history = self.project.history()?;
        let changes = history
            .iter()
            .skip(index)
            .filter(|entry| entry["actor"] == "agent")
            .filter_map(|entry| entry["action"].as_str())
            .filter(|action| {
                matches!(
                    *action,
                    "write_plan"
                        | "undo"
                        | "redo"
                        | "mix_versions"
                        | "resolve_comment"
                        | "add_comment"
                )
            })
            .collect::<Vec<_>>();
        if !changes.is_empty() {
            if self.existing.is_empty() {
                let count = changes
                    .iter()
                    .filter(|&&action| action == "write_plan")
                    .count();
                self.persist_brief(bus, &library, count)?;
            }
            let brief = Brief::load(&self.project)?;
            let settings = Project::open(&self.project.root)?.settings;
            let mut update = crate::review::Update::load(&self.project, brief.versions)?;
            if update.plans != self.existing {
                update.summary =
                    "Storyboard changed. Review it in Versions before making a new preview.".into();
            }
            bus.send(Message::ChatReview(Box::new((settings, brief, update))));
        }
        if !self.manager.stop.cancelled() {
            reply?;
        }
        bus.send(Message::ChatFinished);
        Ok(())
    }

    /// MCP requires consecutive writes and states the new count in each approval.
    /// Read-only questions and rejected proposals leave the project unmodified.
    fn persist_brief(
        &mut self,
        bus: &worker::Bus,
        library: &media_brain::Library,
        count: usize,
    ) -> Result<()> {
        ensure!(
            (1..=self.brief.versions).contains(&count),
            "Check the approved version count."
        );
        self.brief.versions = count;
        crate::creative::attach_assets(&self.project, library, self.brief.look(), bus)?;
        let settings = &mut self.project.settings;
        settings.agent = self.agent_id.clone();
        settings.brand_kit = Some(self.brief.look().name.clone());
        settings.style_cards = self
            .brief
            .style
            .iter()
            .map(|style| style.id.to_string())
            .collect();
        self.project.save()?;
        self.brief.save(&self.project)?;
        let current = Index::open(&self.project.root)?.load()?;
        Inputs::capture(&self.project, &current)?.save(&self.project)
    }
}

impl Studio {
    pub fn check_adapter(&mut self, agent: Detected) {
        self.setup.notice = None;
        if let Some(AdapterStatus::Checking(stop)) = self.agent_checks.get(&agent.id) {
            stop.cancel();
            return;
        }
        let manager = Manager::default();
        self.agent_checks.insert(
            agent.id.clone(),
            AdapterStatus::Checking(manager.stop.clone()),
        );
        let bus = self.bus.clone();
        tokio::task::spawn_blocking(move || {
            let info = manager.check_connection(&agent).ok();
            bus.send(Message::AgentChecked(agent, info));
        });
    }
    pub fn agent_checked(&mut self, agent: Detected, info: Option<acp_client::Connection>) {
        if !self.agents.contains(&agent) {
            return;
        }
        let Some(AdapterStatus::Checking(stop)) = self.agent_checks.remove(&agent.id) else {
            return;
        };
        if !stop.cancelled() {
            self.agent_checks.insert(
                agent.id,
                info.map_or(AdapterStatus::Failed, AdapterStatus::Connected),
            );
        }
    }
    pub fn discovered(&mut self, agents: Vec<Detected>) {
        self.agent_checks.retain(|id, state| {
            let keep = agents
                .iter()
                .any(|agent| &agent.id == id && self.agents.contains(agent));
            if !keep && let AdapterStatus::Checking(stop) = state {
                stop.cancel();
            }
            keep
        });
        self.agents = agents;
        #[cfg(feature = "gpu-tests")]
        if self.agent == "mock" {
            return;
        }
        let next = selected(&self.agents, &self.preferences.agent);
        if self.agent != next {
            self.chat.clear();
            self.agent = next;
        }
    }
    pub fn choose_agent(&mut self, id: String) {
        self.setup.notice = None;
        if self.agent != id {
            self.chat.clear();
        }
        self.agent = id.clone();
        self.preferences.set_agent(id);
        self.dialog = None;
    }
    /// Detecting an executable selects it in the picker. Before sending any
    /// project text, get an explicit choice on this computer, not from a project.
    pub fn agent_ready(&self) -> bool {
        self.agent == "rules"
            || (self.agent != "auto" && self.agent == self.preferences.agent)
            || (cfg!(feature = "gpu-tests") && self.agent == "mock")
    }

    pub fn send_chat(&mut self) {
        if self.busy.is_some() || self.chat.draft.trim().is_empty() {
            return;
        }
        if !self.agent_ready() || self.agent == "rules" {
            self.dialog = Some(Dialog::Agents);
            return;
        }
        let Some(mut project) = self.project.clone() else {
            return;
        };
        if !self.check_drafts(true) {
            return;
        }
        if self.revised_brief() {
            self.status = "The brief changed. Restore it or plan the new versions first.".into();
            self.switch(0);
            self.step = 1;
            return;
        }
        let mut brief = self.brief.clone();
        if self.plans.is_empty() {
            let Ok(blend) = self.blended() else {
                self.status = "Choose a style in Brief before starting the conversation.".into();
                return;
            };
            brief.style = Some(blend);
            project.settings.brief = self.brief_summary();
        }
        let prior = self.chat.history();
        let question = std::mem::take(&mut self.chat.draft);
        self.chat.push(Entry::Question(question.clone()));
        self.player.suspend();
        self.start(Busy::Chat, "Working on your request");
        let manager = self.manager.clone();
        let agent_id = self.agent.clone();
        let selected = self.plans.get(self.selected).map(|p| p.id.clone());
        let playhead_s = self.player.time;
        let workspace = PERSONAS[self.persona];
        let existing = self.plans.clone();
        let mut editors = Vec::new();
        let mut unavailable = Vec::new();
        for (&tab, editor) in &self.editors.tabs {
            if !(1..=4).contains(&tab) || editor.launch.root != project.root {
                continue;
            }
            let Some(document) = editor.launch.document.clone() else {
                continue;
            };
            let status = editor.status();
            if let Some(endpoint) = status
                .endpoint
                .filter(|_| status.phase == craft_host::Phase::Ready)
            {
                editors.push(LinkedEditor {
                    active: self.full_editor() && tab == self.persona,
                    endpoint,
                    document,
                });
            } else {
                unavailable.push(editor.launch.app);
            }
        }
        let task = ChatTurn {
            project,
            brief,
            existing,
            manager,
            agent_id,
            question,
            prior,
            workspace,
            selected,
            playhead_s,
            editors,
            unavailable,
        };
        self.bus.do_work(
            "The agent stopped before finishing. Check its sign-in and the project history, then retry.",
            move |bus| task.run(bus),
        );
    }
    pub fn conversation_log(&mut self, ui: &mut Ui) {
        self.chat.log(ui, self.t, self.busy.is_some());
    }
    pub fn composer(&mut self, ui: &mut Ui) {
        let t = self.t;
        let busy = self.busy.is_some();
        let agent = self.agent_name().to_owned();
        let project = self.project.is_some();
        let ready = self.agent_ready() && self.agent != "rules";
        let hint = if !project {
            "Open a project to chat"
        } else if self.plans.is_empty() {
            "Ask about your footage…"
        } else {
            "Ask about this cut…"
        };
        let mut submit = false;
        let mut field = None;
        let frame = Frame::NONE
            .fill(t.well)
            .stroke(Stroke::new(1., t.edge))
            .inner_margin(Margin::same(8))
            .corner_radius(6);
        let card = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let id = ui.make_persistent_id("agent composer");
            let restoring = std::mem::take(&mut self.chat.focus_draft);
            if !restoring && ui.memory(|m| m.has_focus(id)) && !busy && project {
                submit = ui.input_mut(|i| self.chat.enter(&mut i.events));
            } else {
                self.chat.composing = false;
            }
            ScrollArea::vertical()
                .id_salt("question")
                .max_height(44.)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let r = ui.add_enabled(
                        project,
                        TextEdit::multiline(&mut self.chat.draft)
                            .id(id)
                            .desired_width(f32::INFINITY)
                            .desired_rows(2)
                            .frame(Frame::NONE)
                            .char_limit(4000)
                            .hint_text(hint),
                    );
                    if restoring {
                        let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                        state.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str(&self.chat.draft)));
                        state.store(ui.ctx(), id);
                        r.request_focus();
                        self.player.playing = false;
                    }
                    if r.gained_focus() {
                        self.player.playing = false;
                    }
                    field = Some(r);
                });
            ui.horizontal(|ui| {
                let setup = !ready || self.agent == "rules";
                let copy = if setup { "Choose agent" } else { "Send" };
                let send = ui
                    .add_enabled_ui(
                        !busy && project && (setup || !self.chat.draft.trim().is_empty()),
                        |ui| {
                            button(
                                ui,
                                t,
                                copy,
                                Some(if setup { Icon::Agent } else { Icon::Send }),
                                Kind::Primary,
                            )
                            .on_hover_text(if setup {
                                "Choose an ACP agent to chat"
                            } else {
                                "Enter to send · Shift+Enter for a new line"
                            })
                            .clicked()
                        },
                    )
                    .inner;
                if send {
                    if setup {
                        self.dialog = Some(Dialog::Agents);
                    } else {
                        submit = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let linked = self.editors.tabs.get(&self.persona).filter(|editor| {
                        self.full_editor()
                            && (1..=4).contains(&self.persona)
                            && editor.launch.document.is_some()
                            && self.project.as_ref().is_some_and(|p| editor.launch.root == p.root)
                    });
                    if let Some(editor) = linked {
                        // The timeline may move independently of Studio. Its actual
                        // time and selection are read over the bridge on Send.
                        let context = if editor.status().phase != craft_host::Phase::Ready {
                            "Editor offline".to_string()
                        } else if self.persona == 1 {
                            "Video playhead".to_string()
                        } else {
                            format!("Open {}", PERSONAS[self.persona])
                        };
                        let file = editor.launch.document.as_deref().and_then(|p|p.file_name()).and_then(|f|f.to_str()).unwrap_or("project document");
                        ui.add(egui::Label::new(label(context,12.,t.muted)).truncate())
                            .on_hover_text(format!("Uses the linked {file} when you send. Review proposed edits before applying them."));
                    } else if let Some(plan) = self.plans.get(self.selected) {
                        ui.add(
                            egui::Label::new(label(
                                format!("{}  ·  {:.2} s", plan.id.to_uppercase(), self.player.time),
                                12.,
                                t.muted,
                            ))
                            .truncate(),
                        );
                    } else {
                        ui.add(
                            egui::Label::new(label(PERSONAS[self.persona], 12., t.muted))
                                .truncate(),
                        );
                    }
                });
            });
        });
        if field.as_ref().is_some_and(|r| r.has_focus()) {
            ui.painter().rect_stroke(
                card.response.rect,
                6,
                Stroke::new(1., t.accent),
                egui::StrokeKind::Inside,
            );
        }
        if submit {
            self.send_chat();
        }
        ui.horizontal(|ui| {
            let width = ui.available_width();
            let short = if agent == OFFLINE && width < 225. {
                "Offline · no AI"
            } else {
                &agent
            };
            let wide = ui
                .painter()
                .layout_no_wrap(short.into(), bold(12.), t.text)
                .size()
                .x
                + 48.
                > width;
            if ui
                .add_enabled_ui(!busy, |ui| {
                    button(
                        ui,
                        t,
                        if wide { "Choose agent" } else { short },
                        Some(Icon::Agent),
                        Kind::Secondary,
                    )
                    .on_hover_text(&agent)
                    .clicked()
                })
                .inner
            {
                self.dialog = Some(Dialog::Agents);
            }
        });
        ui.horizontal(|ui|{
            let (r,_)=ui.allocate_exact_size(vec2(15.,15.),egui::Sense::hover());
            icon(ui.painter(),r.center(),15.,Icon::Lock,t.dim);
            let info=match self.agent.as_str(){
                "rules"|"mock"=>"Local processing",
                "auto"=>"Sign in to an ACP agent",
                _ if !ready => "Confirm agent before use",
                _ => "External agent selected",
            };
            ui.label(label(info,12.,t.dim)).on_hover_text("Original media stays on this computer. An external agent may send text and tool results to its provider.");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_notices_stay_visible_but_out_of_followup_requests() {
        let codex = "Warning: Model metadata for `example` not found. Defaulting to fallback metadata; this can degrade performance and cause issues.";
        let claude = "> **Warning:** Auto mode can't check actions in this session. Actions that need the check now ask for your approval. https://example.org/#feature-pass-through";
        for (warning, provider) in [(codex, "Codex"), (claude, "Claude")] {
            let mut chat = Conversation::default();
            chat.stream(&warning[..12], true);
            chat.stream(&warning[12..], true);
            assert!(chat.history().is_empty());
            assert!(message_parts(warning).0.unwrap().starts_with(provider));
            chat.stream("\n\nI saved the title.", true);
            assert_eq!(
                chat.history(),
                vec![("assistant".into(), "I saved the title.".into())]
            );
        }
        for ordinary in [
            "Warning: New timing changes the cut.",
            " > **Warning:** Check the final mix.",
            "Normal reply",
        ] {
            assert_eq!(message_parts(ordinary), (None, ordinary));
        }
    }
    #[test]
    fn only_an_unmodified_press_submits_and_never_during_composition() {
        use egui::{Event, ImeEvent, Modifiers};
        let mut conversation = Conversation::default();
        let enter = |modifiers, repeat| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        let mut modified = vec![
            enter(Modifiers::SHIFT, false),
            enter(Modifiers::ALT, false),
            enter(Modifiers::COMMAND, false),
        ];
        assert!(!conversation.enter(&mut modified));
        assert_eq!(modified.len(), 3);
        let mut plain = vec![enter(Modifiers::NONE, false)];
        assert!(conversation.enter(&mut plain) && plain.is_empty());
        assert!(!conversation.enter(&mut vec![enter(Modifiers::NONE, true)]));
        assert!(!conversation.enter(&mut vec![Event::Ime(ImeEvent::Preedit {
            text: "क".into(),
            active_range_chars: None
        })]));
        assert!(!conversation.enter(&mut vec![enter(Modifiers::NONE, false)]));
        assert!(!conversation.enter(&mut vec![
            Event::Ime(ImeEvent::Commit("कल".into())),
            enter(Modifiers::NONE, false)
        ]));
        assert!(conversation.enter(&mut vec![enter(Modifiers::NONE, false)]));
    }
    #[test]
    fn preserves_streamed_whitespace_and_keeps_tools_out_of_context() {
        let mut c = Conversation::default();
        c.push(Entry::Question("Which take?".into()));
        c.tool("summary", None);
        c.stream("Use", true);
        c.stream(" ", true);
        c.stream("the second take.", true);
        c.tool("summary", Some(true));
        c.finish();
        assert_eq!(
            c.history(),
            vec![
                ("user".into(), "Which take?".into()),
                ("assistant".into(), "Use the second take.".into())
            ]
        );
        assert!(matches!(&c.entries[1], Entry::Tool(_, Some(true))));
        c.note("Exporting");
        c.stream("All ", false);
        c.stream("done.", false);
        assert_eq!(c.history().len(), 2);
        assert!(c.has_chat());
        c.clear();
        assert!(!c.has_chat() && c.history().is_empty());
        assert!(
            matches!(&c.entries[..], [Entry::Status(s), Entry::TaskReply(r)] if s=="Exporting" && r=="All done.")
        );
    }

    #[test]
    fn interrupted_turns_are_editable_but_never_part_of_another_request() {
        let mut c = Conversation::default();
        c.push(Entry::Question("Which take?".into()));
        c.stream("The first.", true);
        c.finish();
        let completed = c.history();
        let request = "Move this clip\nby three frames";
        c.push(Entry::Question(request.into()));
        c.stream("I'm looking at it", true);
        c.tool("video.timeline", None);
        c.interrupt("The agent lost its connection.");
        let stopped = c.entries.len() - 1;
        assert_eq!(c.history(), completed);
        assert!(c.draft.is_empty());
        assert!(matches!(
            c.entries[stopped - 1],
            Entry::Tool(_, Some(false))
        ));
        c.draft = "A new idea".into();
        assert!(!c.edit_request(stopped));
        assert_eq!(c.draft, "A new idea");
        c.draft.clear();
        assert!(c.edit_request(stopped));
        assert_eq!(c.draft, request);
        assert_eq!(c.history(), completed);
        c.clear(); // Changing providers retains only the user's unsent draft.
        assert!(c.history().is_empty() && !c.has_chat());
        assert_eq!(c.draft, request);
        assert!(!c.edit_request(stopped));
    }

    #[test]
    fn an_interrupted_edit_preserves_the_approval_warning_and_later_replies() {
        let mut c = Conversation::default();
        c.push(Entry::Question("Change my title.".into()));
        c.approved();
        c.interrupt("Request stopped.");
        assert!(matches!(
            c.entries.last(),
            Some(Entry::Interrupted(_, true))
        ));
        c.push(Entry::Question("How long is it?".into()));
        c.stream("Five seconds.", true);
        c.finish();
        c.push(Entry::Question("Change it again".into()));
        c.interrupt("Request stopped.");
        assert!(matches!(
            c.entries.last(),
            Some(Entry::Interrupted(_, false))
        ));
        assert_eq!(
            c.history(),
            vec![
                ("user".into(), "How long is it?".into()),
                ("assistant".into(), "Five seconds.".into())
            ]
        );
        for _ in 0..120 {
            c.tool("get_plan", Some(true));
        }
        c.interrupt("Request stopped.");
        assert!(!c.edit_request(c.entries.len() - 1));
    }
    #[test]
    fn prefer_first_detected_adapter_or_explicit_offline_choice_but_never_a_stale_preference() {
        let agent = |id: &str, ready: bool| Detected {
            id: id.into(),
            cli: None,
            adapter: ready.then(|| acp_client::Agent::new(id, id, "/example".into(), vec![])),
        };
        assert_eq!(selected(&[], ""), "auto");
        let list = [
            agent("cli-only", false),
            agent("one", true),
            agent("two", true),
        ];
        assert_eq!(selected(&list, ""), "one");
        assert_eq!(selected(&list, "mock"), "one");
        assert_eq!(selected(&list, "two"), "two");
        assert_eq!(selected(&list, "rules"), "rules");
    }
}
