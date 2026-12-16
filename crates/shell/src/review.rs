//! Review transactions run away from the event loop. Always reread the saved
//! decisions after an agent session, including after cancellation or a partial edit.
use crate::{
    app::{Busy, Dialog, Studio},
    worker::{Bus, EditTask, Message},
};
use anyhow::{Context, Result, ensure};
use egui::{Align, Layout, ScrollArea, Ui};
use mcp_hub::Action;
use media_brain::Index;
use planner::{
    EditPlan,
    agent::read_plan,
    review::{self, Comment, Diff, Direction},
};
use project::Project;
use render_farm::{Output, Report};
use std::{fs, path::PathBuf};
use style_lib::{Feedback, Taste};
use ui_kit::*;

#[derive(Default)]
pub struct Review {
    pub comments: Vec<Comment>,
    pub revisions: Vec<Revisions>,
    pub sources: [usize; 3],
}
#[derive(Default)]
pub struct Revisions {
    pub changes: Vec<(String, Diff, Option<u64>)>,
    pub redo: Option<String>,
    pub rated: Option<bool>,
}
pub struct Update {
    pub review: Review,
    pub plans: Vec<EditPlan>,
    pub ready: bool,
    pub report: Option<Report>,
    pub summary: String,
}

fn current(project: &Project, plans: &[EditPlan], outputs: &[Output], preview: bool) -> bool {
    !plans.is_empty()
        && plans.len() == outputs.len()
        && plans.iter().all(|p| {
            outputs
                .iter()
                .any(|o| o.preview == preview && render_farm::current(project, p, o))
        })
}
impl Update {
    pub fn load(project: &Project, count: usize) -> Result<Self> {
        let lib = Index::open(&project.root)?.load()?;
        if !planner::Inputs::current(project, &lib)? {
            return Ok(Self {
                review: Review::default(),
                plans: Vec::new(),
                ready: false,
                report: None,
                summary: "The source or brief changed. Plan your versions again.".into(),
            });
        }
        let plans = (1..=count.min(10))
            .map(|i| format!("v{i}"))
            .filter(|id| project.root.join(format!("plans/{id}.json")).is_file())
            .map(|id| read_plan(&project.root, &id))
            .collect::<Result<Vec<_>>>()?;
        let ready = fs::read(project.root.join("renders/previews/index.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Output>>(&b).ok())
            .is_some_and(|items| plans.len() == count && current(project, &plans, &items, true));
        let report = fs::read(project.root.join("report.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Report>(&b).ok())
            .filter(|r| ready && current(project, &plans, &r.pack.masters, false));
        let notes = review::comments(project)?;
        let history = project.history()?;
        let revisions = plans
            .iter()
            .map(|plan| {
                let stack = review::history(project, &plan.id)?;
                let rated = history
                    .iter()
                    .rev()
                    .find(|h| h["action"] == "rate_cut" && h["detail"]["id"] == plan.id)
                    .and_then(|h| h["detail"]["picked"].as_bool());
                Ok(Revisions {
                    changes: stack
                        .undo
                        .into_iter()
                        .map(|r| (r.author, r.diff, r.comment))
                        .collect(),
                    redo: stack.redo.last().map(|r| r.diff.summary.clone()),
                    rated,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let last = plans.len().saturating_sub(1);
        let review = Review {
            comments: notes,
            revisions,
            sources: [1.min(last), 0, 3.min(last)],
        };
        Ok(Self {
            plans,
            review,
            ready,
            report,
            summary: String::new(),
        })
    }
}

pub enum Edit {
    Manual(Box<EditPlan>, &'static str),
    Comment(f64, String),
    Retry(u64),
    Mix([String; 3]),
    Restore(Direction),
    Rate(bool),
    Refresh,
}

pub fn profile() -> PathBuf {
    craft_adapter::ModuleHome::standard().root.join("studio")
}
fn learn(bus: &Bus, feedback: Feedback<'_>) -> Result<()> {
    let path = profile();
    fs::create_dir_all(&path)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.join("taste.lock"))?;
    file.lock()?;
    let mut taste = Taste::load(&path)?;
    taste.learn(feedback)?;
    taste.save(&path)?;
    bus.send(Message::Taste(Box::new(taste)));
    Ok(())
}
impl EditTask {
    fn apply(&self, selected: usize, edit: Edit, bus: &Bus) -> Result<String> {
        let p = &self.project;
        let plan = self
            .plans
            .get(selected)
            .context("Choose a version first.")?;
        let id = &plan.id;
        let lib = Index::open(&p.root)?.load()?;
        ensure!(
            read_plan(&p.root, id)? == *plan && planner::Inputs::current(p, &lib)?,
            "The saved version changed."
        );
        let edit = if let Edit::Comment(at, text) = edit {
            let note = review::add_comment(p, "user", id, at, &text)?;
            bus.send(Message::CommentSaved(note.id));
            Edit::Retry(note.id)
        } else {
            edit
        };
        self.queue.control.check()?;
        let summary = match edit {
            Edit::Manual(edited, summary) => {
                review::revise(p, &lib, plan, &edited, summary)?.summary
            }
            Edit::Comment(_, _) => unreachable!(),
            Edit::Retry(number) => {
                let note = review::comments(p)?
                    .into_iter()
                    .find(|n| n.id == number && n.version == *id && !n.resolved)
                    .context("The comment moved.")?;
                let summary = if self.agent == "rules" {
                    let proposed = review::propose(p, &lib, number)?;
                    review::resolve(
                        p,
                        &lib,
                        number,
                        &proposed.plan,
                        &proposed.diff.summary,
                        "rules",
                    )?
                    .summary
                } else {
                    self.run_agent(bus, Action::Comment(number))?;
                    review::comments(p)?
                        .into_iter()
                        .find(|n| n.id == number && n.resolved)
                        .and_then(|n| n.diff)
                        .context("No changes were applied.")?
                        .summary
                };
                if learn(bus, Feedback::Comment(&note.text)).is_err() {
                    bus.send(Message::Info(
                        "Your edit was saved. Check write access to save your style preferences."
                            .into(),
                    ));
                }
                summary
            }
            Edit::Mix(sources) => {
                let [a, b, c] = &sources;
                review::mix_versions(p, &lib, id, [a, b, c], "user")?
                    .diff
                    .summary
            }
            Edit::Restore(direction) => {
                review::restore(p, &lib, id, direction, "user")?;
                match direction {
                    Direction::Undo => "Undid the last change.",
                    Direction::Redo => "Reapplied the change.",
                }
                .into()
            }
            Edit::Rate(picked) => {
                let card = planner::observation(plan, &self.brief)?;
                learn(
                    bus,
                    if picked {
                        Feedback::Pick(&card)
                    } else {
                        Feedback::Reject(&card)
                    },
                )?;
                p.record(
                    "user",
                    "rate_cut",
                    serde_json::json!({"id":id, "picked":picked}),
                )?;
                return Ok("Updated My style for future edits.".into());
            }
            Edit::Refresh => "Refreshed the preview.".into(),
        };
        let updated = read_plan(&p.root, id)?;
        self.queue.control.check()?;
        render_farm::refresh_preview(p, &lib, &updated, &self.queue)?;
        bus.send(Message::Documents(module_manager::required(&p.root)));
        Ok(summary)
    }
}

impl Studio {
    pub fn review_edit(&mut self, edit: Edit) {
        if self.busy.is_some() || self.plans.get(self.selected).is_none() {
            return;
        }
        if matches!(edit, Edit::Comment(..) | Edit::Retry(_)) && !self.agent_ready() {
            self.dialog = Some(Dialog::Agents);
            return;
        }
        let Some(project) = self.project.clone() else {
            return;
        };
        let rating = matches!(edit, Edit::Rate(_));
        if !rating && !matches!(edit, Edit::Manual(..)) && !self.check_drafts(false) {
            return;
        }
        if !rating && !self.require(&[craft_adapter::App::Video]) {
            return;
        }
        self.dialog = None;
        self.player.playing = false;
        let (title, guidance) = match &edit {
            Edit::Manual(..) => (
                "Saving your changes and updating the preview",
                "The edit couldn’t finish. Check that the media is available, then refresh the preview in Review.",
            ),
            Edit::Rate(_) => (
                "Updating your taste profile",
                "Your preference could not be saved. Check the app data folder and retry.",
            ),
            Edit::Comment(..) | Edit::Retry(_) => (
                "Applying feedback at the playhead",
                "The edit could not finish. Check History for an open note and retry with “faster here”, “use another take” or “louder music”.",
            ),
            Edit::Mix(_) => (
                "Combining the selected beats",
                "These parts could not be mixed. Choose different shots and a middle with at least three beats.",
            ),
            Edit::Restore(_) => (
                "Restoring the storyboard",
                "This revision could not be restored. Reopen the project to check its latest changes.",
            ),
            Edit::Refresh => (
                "Refreshing the preview",
                "The preview could not render. Check the installed editors and try again.",
            ),
        };
        self.start(Busy::Review, title);
        let selected = self.selected;
        let task = self.edit_task(project, Action::Preview);
        self.bus.do_work(guidance, move |bus| {
            let result = task.apply(selected, edit, bus);
            let mut update = Update::load(&task.project, task.plans.len())?;
            if let Ok(summary) = &result {
                update.summary = summary.clone();
            }
            bus.send(Message::Reviewed(Box::new(update)));
            result.map(|_| ())
        });
    }
    pub fn review_tools(&mut self, ui: &mut Ui) {
        let t = self.t;
        let mut edit = None;
        let revision = self.review.revisions.get(self.selected);
        let undo = revision.and_then(|r| r.changes.last());
        let redo = revision.and_then(|r| r.redo.as_deref());
        let rating = revision.and_then(|r| r.rated);
        ui.add_enabled_ui(self.busy.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if self.plans.len() > 1
                    && button(ui, t, "Mix and match", Some(Icon::Studio), Kind::Secondary).clicked()
                {
                    self.review.sources[1] = self.selected;
                    self.dialog = Some(Dialog::Mix);
                }
                if button(ui, t, "History", Some(Icon::Clock), Kind::Secondary).clicked() {
                    self.dialog = Some(Dialog::History);
                }
                for (title, direction, tip) in [
                    ("Undo", Direction::Undo, undo.map(|s| s.1.summary.as_str())),
                    ("Redo", Direction::Redo, redo),
                ] {
                    ui.add_enabled_ui(tip.is_some(), |ui| {
                        if button(ui, t, title, None, Kind::Ghost)
                            .on_hover_text(tip.unwrap_or("No more changes"))
                            .clicked()
                        {
                            edit = Some(Edit::Restore(direction));
                        }
                    });
                }
                if !self.approved {
                    if action(ui, t, "Refresh preview") {
                        edit = Some(Edit::Refresh);
                    }
                } else {
                    for (title, pick) in [("Pick", true), ("Reject", false)] {
                        let on = rating == Some(pick);
                        if button(ui, t, title, None, if on { Kind::On } else { Kind::Chip })
                            .on_hover_text("Teach My style what to look for in future edits")
                            .clicked()
                            && !on
                        {
                            edit = Some(Edit::Rate(pick));
                        }
                    }
                }
            });
        });
        if let Some(edit) = edit {
            self.review_edit(edit);
        }
    }
    pub fn moment_note(&mut self, ui: &mut Ui) {
        let t = self.t;
        line(ui, t);
        let plan = &self.plans[self.selected];
        let length = plan.duration();
        let tag = format!("{}   ·   {:.2} s", plan.id.to_uppercase(), self.player.time);
        ui.horizontal(|ui| {
            ui.label(heading("Edit this moment", 13., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                pill(ui, &tag, t.strong)
            });
        });
        let hint = if self.persona == 4 {
            "Try “louder music”"
        } else {
            "Try “faster here”"
        };
        let field = ui.add(
            egui::TextEdit::singleline(&mut self.comment)
                .id_salt("workspace comment")
                .desired_width(f32::INFINITY)
                .char_limit(2000)
                .hint_text(hint),
        );
        if field.gained_focus() {
            self.player.playing = false;
        }
        let clicked = ui
            .horizontal(|ui| {
                let send = ui
                    .add_enabled_ui(!self.comment.trim().is_empty(), |ui| {
                        button(ui, t, "Apply note", Some(Icon::Comment), Kind::Chip).clicked()
                    })
                    .inner;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glyph(ui, t, Icon::Clock, "View comments and edits") {
                        self.dialog = Some(Dialog::History);
                    }
                });
                send
            })
            .inner;
        if clicked || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
            self.send_note(length);
        }
    }
    fn send_note(&mut self, length: f64) {
        if self.comment.trim().is_empty() {
            self.status = "Write a change at the playhead, such as “louder music”.".into();
        } else {
            self.review_edit(Edit::Comment(
                self.player.time.min(length - 0.001),
                self.comment.clone(),
            ));
        }
    }
    pub fn review_comment(&mut self, ui: &mut Ui, length: f64) {
        let t = self.t;
        let mut send = false;
        ui.add_enabled_ui(self.busy.is_none() && self.approved, |ui| {
            ui.horizontal(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.comment)
                        .desired_width((ui.available_width() - 175.).max(120.))
                        .char_limit(2000)
                        .hint_text(format!(
                            "At {}  ·  Try “faster here” or “use another take”",
                            crate::workspace::timecode(self.player.time)
                        )),
                );
                send = (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || button(ui, t, "Add comment", Some(Icon::Comment), Kind::Secondary).clicked();
            });
        });
        if send {
            self.send_note(length);
        }
        if let Some(last) = self
            .review
            .comments
            .iter()
            .rev()
            .find(|n| n.version == self.plans[self.selected].id)
        {
            ui.horizontal_wrapped(|ui| {
                pill(
                    ui,
                    if last.resolved { "Resolved" } else { "Open" },
                    if last.resolved { t.strong } else { t.warning },
                );
                ui.label(label(
                    format!(
                        "{}  ·  {}",
                        crate::workspace::timecode(last.at_s),
                        last.text
                    ),
                    13.,
                    t.text,
                ));
                if ghost(ui, t, "See changes") {
                    self.dialog = Some(Dialog::History);
                }
            });
            if let Some(diff) = &last.diff {
                ui.label(label(&diff.summary, 13., t.muted));
            }
        }
    }
    pub fn history_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        let Some(plan) = self.plans.get(self.selected) else {
            return;
        };
        let mut retry = None;
        ui.label(heading(
            format!("{}  /  {}", plan.id.to_uppercase(), plan.strategy.title()),
            16.,
            t.text,
        ));
        ScrollArea::vertical()
            .max_height((ui.ctx().content_rect().height() - 235.).min(480.))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut empty = true;
                for note in self
                    .review
                    .comments
                    .iter()
                    .rev()
                    .filter(|n| n.version == plan.id)
                {
                    empty = false;
                    card(t, 12).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            if choice(ui, t, &format!("{:.2} s", note.at_s), false) {
                                self.player.seek(note.at_s);
                                self.dialog = None;
                            }
                            pill(
                                ui,
                                if note.resolved { "Resolved" } else { "Open" },
                                if note.resolved { t.strong } else { t.warning },
                            );
                            if !note.resolved && ghost(ui, t, "Try again") {
                                retry = Some(note.id);
                            }
                        });
                        ui.label(heading(&note.text, 14., t.text));
                        if let Some(diff) = &note.diff {
                            changes(ui, t, diff);
                        }
                    });
                }
                if let Some(revs) = self.review.revisions.get(self.selected) {
                    for (actor, diff, note) in revs.changes.iter().rev() {
                        if note.is_some() {
                            continue;
                        }
                        empty = false;
                        ui.label(heading(
                            format!(
                                "{} change",
                                match actor.as_str() {
                                    "user" => "Your",
                                    "rules" => crate::chat::OFFLINE,
                                    _ => "Agent",
                                }
                            ),
                            13.,
                            t.strong,
                        ));
                        changes(ui, t, diff);
                        line(ui, t);
                    }
                    if let Some(next) = &revs.redo {
                        ui.label(label(format!("Next redo  ·  {next}"), 13., t.dim));
                        empty = false;
                    }
                }
                if empty {
                    ui.label(label(
                        "Add a comment at the playhead to make your first change.",
                        14.,
                        t.muted,
                    ));
                }
            });
        ui.add_space(8.);
        if action(ui, t, "Done") {
            self.dialog = None;
        }
        if let Some(id) = retry {
            self.review_edit(Edit::Retry(id));
        }
    }
    pub fn mix_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        if self.plans.is_empty() {
            return;
        }
        ui.label(label(
            format!(
                "Choose an opening, middle and ending for {}. Undo restores the previous version.",
                self.plans[self.selected].id.to_uppercase()
            ),
            14.,
            t.muted,
        ));
        for (i, title) in ["Hook", "Middle", "Ending"].iter().enumerate() {
            ui.add_space(6.);
            ui.label(heading(*title, 14., t.text));
            ui.horizontal_wrapped(|ui| {
                for (n, p) in self.plans.iter().enumerate() {
                    if choice(ui, t, &p.id.to_uppercase(), self.review.sources[i] == n) {
                        self.review.sources[i] = n;
                    }
                }
            });
            if let Some(s) = self.plans.get(self.review.sources[i]) {
                ui.label(label(s.strategy.title(), 12., t.dim));
            }
        }
        ui.add_space(8.);
        let parts = self.review.sources.map(|i| self.plans.get(i));
        if let [Some(a), Some(b), Some(c)] = parts {
            let target = &self.plans[self.selected];
            let changes = b.beats.len() >= 3
                && (b.beats != target.beats
                    || a.beats.first() != target.beats.first()
                    || c.beats.last() != target.beats.last()
                    || b.music != target.music);
            let ids = [a.id.clone(), b.id.clone(), c.id.clone()];
            ui.horizontal(|ui| {
                if ghost(ui, t, "Cancel") {
                    self.dialog = None;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(changes, |ui| {
                        if action(ui, t, "Apply mix") {
                            self.review_edit(Edit::Mix(ids));
                        }
                    });
                });
            });
        }
    }
}
fn changes(ui: &mut Ui, t: Palette, diff: &Diff) {
    ui.label(label(&diff.summary, 13., t.muted));
    for change in &diff.changes {
        ui.label(heading(&change.field, 12., t.text));
        ui.columns(2, |cols| {
            for (column, heading_text, text) in
                [(0, "Before", &change.before), (1, "After", &change.after)]
            {
                cols[column].label(heading(heading_text, 11., t.dim));
                cols[column].label(label(
                    text,
                    12.,
                    if column == 0 { t.muted } else { t.strong },
                ));
            }
        });
    }
}
