use super::*;
use crate::worker::{Bus, Message};
use egui::TextureHandle;
use render_farm::CoverChoice;

#[derive(Default)]
pub struct Covers {
    drafts: [Option<TextureHandle>; 3],
    choice: [Option<CoverChoice>; 3],
    edits: [Option<String>; 3],
    pub(super) show_saved: bool,
}

impl Covers {
    pub fn load(bus: &Bus, project: &project::Project, plans: &[EditPlan]) -> Self {
        let mut state = Self::default();
        for i in 0..3 {
            if let Some(choice) = CoverChoice::load(project, i)
                && plans.contains(&choice.plan)
            {
                let path = PathBuf::from(format!("renders/previews/thumbnail-{}.png", i + 1));
                state.drafts[i] = project
                    .scoped(&path)
                    .ok()
                    .and_then(|file| bus.texture(&file, 680).ok());
                state.choice[i] = Some(choice);
            }
        }
        state
    }
    pub fn has_draft(&self, slot: usize) -> bool {
        self.drafts.get(slot).is_some_and(Option::is_some)
    }
    pub(super) fn edited(&self) -> Option<usize> {
        self.edits.iter().position(Option::is_some)
    }
    pub(super) fn reset(&mut self, slot: usize) {
        self.edits[slot] = None;
    }
    pub(super) fn discard_changed(&mut self, plans: &[EditPlan]) {
        for (i, choice) in self.choice.iter_mut().enumerate() {
            if choice.as_ref().is_some_and(|c| !plans.contains(&c.plan)) {
                *choice = None;
                self.drafts[i] = None;
            }
        }
        self.show_saved = false;
    }
    pub fn saved(
        &mut self,
        slot: usize,
        preview: bool,
        texture: TextureHandle,
        design: CoverChoice,
    ) {
        self.drafts[slot] = preview.then_some(texture);
        self.choice[slot] = Some(design);
        self.edits[slot] = None;
        self.show_saved = true;
    }
}

impl Studio {
    pub(super) fn cover_texture(&self, slot: usize) -> Option<&TextureHandle> {
        if self.report.is_some() {
            self.covers.get(slot)
        } else {
            self.workspace.covers.drafts.get(slot)?.as_ref()
        }
    }

    pub(super) fn cover_tools(&mut self, ui: &mut Ui, plan: &EditPlan, ready: bool) {
        let t = self.t;
        let preview = self.report.is_none();
        ui.label(heading("Choose a cover", 16., t.text));
        ui.horizontal(|ui| {
            for slot in 0..3 {
                if choice(
                    ui,
                    t,
                    &format!("No. {}", slot + 1),
                    slot == self.editors.cover,
                ) {
                    self.editors.cover = slot;
                    self.workspace.covers.show_saved = self.cover_texture(slot).is_some();
                    self.player.playing = false;
                }
            }
        });
        let i = self.editors.cover;
        let saved = self.cover_texture(i).is_some();
        let room = (ui.available_height() - 46.).max(50.);
        let state = &mut self.workspace.covers;
        let mut picked = plan;
        let mut time = self.player.time;
        let mut can_save = ready;
        let mut title = String::new();
        ScrollArea::vertical()
            .id_salt(("cover", i))
            .auto_shrink([false, false])
            .max_height(room)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if saved {
                    ui.horizontal_wrapped(|ui| {
                        if choice(ui, t, "Saved", state.show_saved) {
                            state.show_saved = true;
                            self.player.playing = false;
                        }
                        if choice(ui, t, "Pick frame", !state.show_saved) {
                            state.show_saved = false;
                        }
                    });
                }
                let saved_choice = state.choice[i].as_ref();
                if state.show_saved && saved {
                    if let Some(design) = saved_choice {
                        picked = &design.plan;
                        time = design.at;
                    } else {
                        ui.label(label("This cover was made during export. Choose Pick frame to replace it.", 13., t.muted));
                        can_save = false;
                        return;
                    }
                }
                let initial = saved_choice.map(|c| c.headline.clone())
                    .unwrap_or_else(|| render_farm::cover_headline(picked, i, &self.project.as_ref().unwrap().settings.name));
                title = state.edits[i].as_ref().unwrap_or(&initial).clone();
                ui.label(heading("Headline", 13., t.text));
                let field = egui::TextEdit::singleline(&mut title)
                    .char_limit(48)
                    .desired_width(f32::INFINITY)
                    .hint_text("Cover headline");
                if ui.add_enabled(self.busy.is_none(), field).changed() {
                    self.player.playing = false;
                    state.edits[i] = (title != initial).then(|| title.clone());
                }
                ui.horizontal(|ui| {
                    ui.label(label(format!("{}  ·  {}", picked.id.to_uppercase(),timecode(time)), 13., t.strong));
                    if state.edits[i].is_some() {
                        pill(ui, "Unsaved", t.warning);
                    }
                });
                let guidance = if !ready {
                    "Approve your storyboard in Studio, then choose a frame."
                } else if state.show_saved && saved {
                    "This is the saved image. Edit its headline or choose Pick frame for a different shot."
                } else if preview {
                    "Scrub to a frame. Export will rebuild your cover at full resolution."
                } else {
                    "Scrub to a frame. Saving replaces this cover and keeps the previous files in revisions."
                };
                ui.label(label(guidance, 12.5, t.muted));
            });
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(
                can_save && self.busy.is_none() && !title.trim().is_empty(),
                |ui| {
                    save = button(ui, t, "Save cover", Some(Icon::Photo), Kind::Primary).clicked();
                },
            );
            if state.edits[i].is_some() && self.busy.is_none() && ghost(ui, t, "Reset") {
                state.edits[i] = None;
            }
        });
        if save {
            let design = CoverChoice {
                plan: picked.clone(),
                at: time,
                headline: title,
            };
            self.player.playing = false;
            self.save_cover(design, i, preview);
        }
    }
    fn save_cover(&mut self, design: CoverChoice, slot: usize, preview: bool) {
        if !self.require(&[App::Photo, App::Video]) {
            return;
        }
        let Some(project) = self.project.clone() else {
            return;
        };
        let report = self.report.clone();
        self.start(Busy::Export, "Making the editable cover");
        let queue = self.queue.clone();
        self.bus.do_work(
            "The cover couldn’t be saved. Check the frame and your installed editors, then try again.",
            move |bus| {
                let path = design.save(&project, slot, preview, &queue)?;
                if let Some(report) = report {
                    bus.send(Message::Covers(bus.covers(&project, &report)));
                }
                let texture = bus.texture(&project.scoped(&path)?, 680)?;
                bus.send(Message::CoverSaved(slot, preview, texture, Box::new(design)));
                Ok(())
            },
        );
    }
}
