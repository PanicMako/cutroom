//! Protect in-memory edits across persona changes and actions which replace
//! the decisions on disk. A tab switch alone never discards an edit.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pending {
    Storyboard(usize),
    Cut { version: usize, tab: usize },
    Headline(usize),
    Drawing(usize),
}

impl Pending {
    fn tab(self) -> usize {
        match self {
            Self::Storyboard(_) => 0,
            Self::Cut { tab, .. } | Self::Drawing(tab) => tab,
            Self::Headline(_) => 3,
        }
    }
}

impl Workspace {
    pub fn pending_cut(&self) -> Option<Pending> {
        self.drafts
            .iter()
            .filter(|(_, d)| d.working != d.original)
            .min_by_key(|(index, _)| *index)
            .map(|(&version, draft)| Pending::Cut {
                version,
                tab: draft.tab,
            })
            .or_else(|| self.covers.edited().map(Pending::Headline))
    }
    pub fn pending(&self) -> Option<Pending> {
        self.pending_cut().or_else(|| {
            (5..=6)
                .find(|&tab| self.artwork.changed(tab))
                .map(Pending::Drawing)
        })
    }
    fn discard(&mut self, pending: Pending) {
        match pending {
            Pending::Storyboard(_) => {}
            Pending::Cut { version, .. } => {
                self.drafts.remove(&version);
            }
            Pending::Headline(i) => self.covers.reset(i),
            Pending::Drawing(tab) => self.artwork.reset(tab),
        }
    }
}

impl Studio {
    pub fn check_drafts(&mut self, all: bool) -> bool {
        let pending = if all {
            self.workspace.pending()
        } else {
            self.workspace.pending_cut()
        };
        if let Some(change) = pending.or_else(|| self.board_changes.pending()) {
            self.dialog = Some(Dialog::Pending(change));
            return false;
        }
        true
    }
    pub fn check_editor_draft(&mut self, tab: usize) -> bool {
        if tab < 5 {
            return self.check_drafts(false);
        }
        if self.workspace.artwork.changed(tab) {
            self.dialog = Some(Dialog::Pending(Pending::Drawing(tab)));
            return false;
        }
        true
    }
    pub fn pending_dialog(&mut self, ui: &mut Ui, pending: Pending) {
        let t = self.t;
        let tab = pending.tab();
        let description = match pending {
            Pending::Storyboard(i) => format!(
                "V{} has storyboard changes. Return to Versions and choose Approve and preview to save them.",
                i + 1
            ),
            Pending::Cut { version, .. } => format!(
                "V{} has edits that haven’t been applied. Review them in {} before continuing.",
                version + 1,
                PERSONAS[tab]
            ),
            Pending::Headline(i) => format!(
                "Cover {} has a new headline. Save the cover in Photo to keep your changes.",
                i + 1
            ),
            Pending::Drawing(_) => format!(
                "Save your work in {} to keep the new layers and settings.",
                PERSONAS[tab]
            ),
        };
        ui.label(label(description, 14., t.text));
        let restore = tab < 5 && self.revised_brief();
        if restore {
            ui.label(label(
                "Returning to this edit restores its previous brief.",
                13.,
                t.muted,
            ));
        }
        ui.add_space(9.);
        ui.add_enabled_ui(self.busy.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if button(ui, t, "Discard draft", None, Kind::Warning).clicked() {
                    if let Pending::Storyboard(i) = pending {
                        self.discard_board(i);
                    } else {
                        self.workspace.discard(pending);
                    }
                    self.dialog = None;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, t, "Review changes") {
                        if restore {
                            self.restore_brief();
                        }
                        match pending {
                            Pending::Storyboard(i) => {
                                self.selected = i;
                                self.step = 2;
                                self.player.reset();
                            }
                            Pending::Cut { version, .. } if self.selected != version => {
                                self.selected = version;
                                self.player.reset();
                            }
                            Pending::Headline(i) => self.editors.cover = i,
                            _ => {}
                        }
                        self.switch(tab);
                        self.use_quick_tools();
                    }
                });
            });
        });
    }
}
