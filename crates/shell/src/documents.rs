//! All transitions which replace a live document go through the same guard.
//! A fresh query runs after input is gated. Only the embedded application's
//! own close handler can approve Photo or Animation's multi-document state.
use crate::{
    app::{Dialog, Studio},
    worker::Import,
};
use craft_adapter::{APPS, App, Intent};
use craft_host::{Editor, Phase};
use egui::{Context, Ui};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use ui_kit::{PERSONAS, action, ghost, label};

pub enum Transition {
    Quit,
    Restart,
    Project(Import),
    Document { tab: usize, index: Option<usize> },
    Module(App, module_manager::Action),
}

impl Transition {
    fn affects(&self, tab: usize) -> bool {
        match self {
            Self::Quit | Self::Restart | Self::Project(_) => true,
            Self::Document { tab: n, .. } => *n == tab,
            Self::Module(app, _) => APPS[tab - 1] == *app,
        }
    }

    fn purpose(&self) -> &'static str {
        match self {
            Self::Quit => "quitting",
            Self::Restart => "restarting for the update",
            Self::Project(_) => "switching projects",
            Self::Document { .. } => "switching documents",
            Self::Module(..) => "changing this editor",
        }
    }
}

enum Check {
    Starting,
    Saved(Receiver<Option<bool>>),
    Close(Receiver<bool>),
    Allowed,
    Dirty,
    Veto,
    Unavailable,
}

impl Check {
    fn poll(&mut self, editor: &Editor, ctx: &Context) {
        if editor.checking_files() {
            *self = Self::Veto;
            return;
        }
        let state = editor.status();
        match state.phase {
            Phase::Failed | Phase::Missing => {
                *self = Self::Unavailable;
                return;
            }
            Phase::Closed => {
                *self = Self::Allowed;
                return;
            }
            Phase::Starting => return,
            Phase::Ready => {}
        }
        *self = match self {
            Self::Starting if matches!(editor.launch.app, App::Animation | App::Photo) => {
                Self::Close(editor.ask_close())
            }
            Self::Starting => {
                let Some(endpoint) = state.endpoint else {
                    return;
                };
                let (tx, rx) = mpsc::channel();
                let wake = ctx.clone();
                std::thread::spawn(move || {
                    let saved = endpoint
                        .session(Duration::from_secs(4))
                        .ok()
                        .and_then(|mut s| {
                            let ui = s.execute(Intent::UiInspect).ok()?;
                            s.saved(&ui)
                        });
                    let _ = tx.send(saved);
                    wake.request_repaint();
                });
                Self::Saved(rx)
            }
            Self::Saved(rx) => match rx.try_recv() {
                Ok(Some(true)) => Self::Close(editor.ask_close()),
                Ok(Some(false)) => Self::Dirty,
                Err(TryRecvError::Empty) => return,
                _ => Self::Unavailable,
            },
            Self::Close(rx) => match rx.try_recv() {
                Ok(true) => Self::Allowed,
                Ok(false) => Self::Veto,
                Err(TryRecvError::Empty) => return,
                Err(_) => Self::Unavailable,
            },
            _ => return,
        }
    }
}

pub struct Guard {
    goal: Transition,
    checks: Vec<(usize, Check)>,
    start: Instant,
}

impl Studio {
    pub fn protect_documents(&mut self, goal: Transition) {
        if self.editors.guard.is_some() || self.busy.is_some() {
            return;
        }
        let checks = (1..=APPS.len())
            .filter(|&tab| self.has_session(tab) && goal.affects(tab))
            .map(|tab| (tab, Check::Starting))
            .collect::<Vec<_>>();
        if checks.is_empty() {
            self.finish_transition(goal);
            return;
        }
        self.dialog = Some(Dialog::Checking);
        self.editors.guard = Some(Guard {
            goal,
            checks,
            start: Instant::now(),
        });
        self.bus.ctx.request_repaint();
    }

    pub fn poll_documents(&mut self, ctx: &Context) {
        let Some(mut guard) = self.editors.guard.take() else {
            return;
        };
        if !matches!(self.dialog, Some(Dialog::Checking | Dialog::Unsaved(_))) {
            // Closing the modal, including with Escape, cancels the whole operation.
            return;
        }
        if self.busy.is_some() {
            self.dialog = None;
            return;
        }
        for (tab, check) in &mut guard.checks {
            if let Some(editor) = self.editors.tabs.get(tab) {
                check.poll(editor, ctx);
            } else {
                *check = Check::Allowed; // already retired by the clean idle path
            }
        }
        for (tab, check) in &guard.checks {
            let tab = *tab;
            match check {
                Check::Veto | Check::Unavailable => {
                    self.resume_editor(tab);
                    self.status = if matches!(check, Check::Veto) {
                        format!(
                            "Finish the dialog in {}, then try {} again.",
                            PERSONAS[tab],
                            guard.goal.purpose()
                        )
                    } else {
                        format!(
                            "Couldn’t check your changes in {}. Review the document and try again.",
                            PERSONAS[tab]
                        )
                    };
                    return;
                }
                Check::Dirty => {
                    self.dialog = Some(Dialog::Unsaved(tab));
                    self.editors.guard = Some(guard);
                    return;
                }
                _ => {}
            }
        }
        if guard
            .checks
            .iter()
            .all(|(_, check)| matches!(check, Check::Allowed))
        {
            self.dialog = None;
            self.finish_transition(guard.goal);
        } else if guard.start.elapsed() > Duration::from_secs(48) {
            self.dialog = None;
            self.status = "One editor didn’t answer. Check its document, then try again.".into();
        } else {
            self.editors.guard = Some(guard);
            ctx.request_repaint_after(Duration::from_millis(32));
        }
    }

    fn finish_transition(&mut self, goal: Transition) {
        match goal {
            Transition::Restart => self.restart_after_update(),
            Transition::Quit => {
                self.editors.exit_confirmed = true;
                self.bus.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Transition::Project(request) => self.begin_import(request),
            Transition::Module(app, op) => self.change_module(app, op),
            Transition::Document { tab, index } => {
                if let Some(index) = index {
                    match tab {
                        3 => self.editors.cover = index,
                        2 => self.editors.graphic = index,
                        _ if index < self.plans.len() => {
                            self.selected = index;
                            self.player.reset();
                            self.editors.graphic = 0;
                        }
                        _ => return,
                    }
                }
                self.editors.deferred.remove(&tab);
                self.close_editor(tab, true);
            }
        }
    }

    pub fn check_document_dialog(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Checking for unsaved work…");
        });
        if ghost(ui, self.t, "Cancel") {
            self.dialog = None;
        }
    }

    pub fn unsaved_dialog(&mut self, ui: &mut Ui, tab: usize) {
        let Some(guard) = &self.editors.guard else {
            return;
        };
        let name = PERSONAS[tab];
        let goal = guard.goal.purpose();
        ui.label(label(
            format!("{name} has unsaved changes. Save your work before {goal}."),
            13.,
            self.t.text,
        ));
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            if ghost(ui, self.t, "Stay here") {
                self.dialog = None;
                self.editors.guard = None;
            }
            // Use the editor's real Save / Don't save / Cancel decision.
            // This also covers untitled projects with no path to revert to.
            // A veto brings the editor's own prompt into the foreground.
            if ghost(ui, self.t, "Save or discard…")
                && let Some(guard) = &mut self.editors.guard
                && let Some((_, check)) = guard.checks.iter_mut().find(|(n, _)| *n == tab)
                && matches!(check, Check::Dirty)
                && let Some(editor) = self.editors.tabs.get(&tab)
            {
                *check = Check::Close(editor.ask_close());
                guard.start = Instant::now();
                self.dialog = Some(Dialog::Checking);
            }
            if action(ui, self.t, &format!("Review in {name}")) {
                self.editors.guard = None;
                self.resume_editor(tab);
            }
        });
    }

    /// An explicit, destructive document command. Only offered for a linked
    /// Video timeline. Ordinary navigation never silently discards changes.
    pub fn revert_dialog(&mut self, ui: &mut Ui) {
        ui.label(label("Discard unsaved timeline changes and return to the saved version? Your original footage stays intact.", 13., self.t.text));
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if ghost(ui, self.t, "Keep changes") {
                self.dialog = None;
            }
            if action(ui, self.t, "Discard changes")
                && self.busy.is_none()
                && self.persona == 1
                && self
                    .editors
                    .tabs
                    .get(&1)
                    .is_some_and(|e| e.launch.document.is_some() && !e.checking_files())
            {
                self.editors.revert_video = true;
                self.close_editor(1, self.full_editor());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guard_only_affects_documents_that_will_be_replaced() {
        for n in 1..=6 {
            assert!(Transition::Quit.affects(n));
            assert!(Transition::Restart.affects(n));
            assert!(Transition::Project(Import::Files(vec![])).affects(n));
            let change = Transition::Module(App::Photo, module_manager::Action::Uninstall);
            assert_eq!(change.affects(n), n == 3);
            let doc = Transition::Document {
                tab: 5,
                index: None,
            };
            assert_eq!(doc.affects(n), n == 5);
        }
    }
}
