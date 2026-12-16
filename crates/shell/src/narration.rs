//! Extra editions are created from an approved master. Recording permission
//! is per file and per export. It is never a persistent application setting.
use crate::{
    app::{Busy, Studio},
    worker::{Message, Picker},
};
use egui::{Align, Layout, Ui};
use render_farm::edition::{Recording, Request};
use std::path::PathBuf;
use ui_kit::*;

#[derive(Default)]
pub struct Narration {
    pub request: Request,
    pub finished: Option<PathBuf>,
}
impl Narration {
    pub fn select(&mut self, path: PathBuf) {
        self.request.recording = Some(Recording {
            path,
            consent: false,
        });
        self.finished = None;
    }
}
impl Studio {
    pub fn narration_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        let Some(plan) = self.plans.get(self.selected) else {
            self.dialog = None;
            return;
        };
        let seconds = plan.duration();
        let version = plan.id.to_uppercase();
        if let Some(path) = self.narration.finished.clone() {
            ui.label(heading("Your edition is ready", 16., t.text));
            ui.label(label(
                "The original movie and dialogue are still available.",
                14.,
                t.muted,
            ));
            ui.horizontal(|ui| {
                if ghost(ui, t, "Close") {
                    self.dialog = None;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, t, "Show edition") {
                        self.reveal(path);
                    }
                });
            });
            return;
        }
        if self.busy.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(label(&self.progress.0, 14., t.text));
                if ghost(ui, t, "Stop") {
                    self.stop();
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            pill(ui, &version, t.strong);
            ui.label(heading(
                format!("{}   ·   {:.2} s", plan.strategy.title(), seconds),
                16.,
                t.text,
            ));
        });
        ui.label(label(
            "Record along to this cut, starting at zero. Your recording replaces the dialogue in a separate edit. The music and effects stay in place.",
            13.,
            t.muted,
        ));
        ui.add_space(5.);
        card(t, 12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if button(
                    ui,
                    t,
                    "Choose recording",
                    Some(Icon::Sound),
                    Kind::Secondary,
                )
                .clicked()
                {
                    self.bus.pick(Picker::Voice);
                }
                if let Some(recording) = &self.narration.request.recording {
                    let name = recording
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy();
                    ui.label(label(
                        name.chars().take(56).collect::<String>(),
                        13.,
                        t.text,
                    ));
                    if ghost(ui, t, "Remove") {
                        self.narration.request.recording = None;
                    }
                } else {
                    ui.label(label("Or drop your own audio file here", 13., t.muted));
                }
            });
            let mut off = false;
            let recording = &mut self.narration.request.recording;
            ui.add_enabled_ui(recording.is_some(), |ui| {
                ui.checkbox(
                    recording.as_mut().map_or(&mut off, |r| &mut r.consent),
                    "This is my voice and I consent to using it in this edition",
                );
            });
        });
        #[cfg(feature = "translations")]
        self.language_editor(ui);
        let valid = self
            .narration
            .request
            .validate(&self.plans[self.selected])
            .is_ok();
        ui.horizontal(|ui| {
            if ghost(ui, t, "Cancel") {
                self.dialog = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(valid, |ui| action(ui, t, "Export edition"))
                    .inner
                {
                    self.export_edition();
                }
            });
        });
    }
    fn export_edition(&mut self) {
        let Some(p) = self.project.clone() else {
            return;
        };
        let plan = self.plans[self.selected].clone();
        let request = self.narration.request.clone();
        if request.validate(&plan).is_err() || self.busy.is_some() || self.report.is_none() {
            return;
        }
        if !self.require(&[craft_adapter::App::Video]) {
            return;
        }
        self.start(Busy::Export, "Exporting a separate edition");
        let queue = self.queue.clone();
        self.bus.do_work("The edition could not render. Check that the recording fits the cut and the editors are installed.", move |bus| {
            let lib = media_brain::Index::open(&p.root)?.load()?;
            let path = render_farm::edition::export(&p, &lib, &plan, &request, &queue)?;
            bus.send(Message::Edition(path));
            Ok(())
        });
    }
    #[cfg(feature = "translations")]
    fn language_editor(&mut self, ui: &mut Ui) {
        use egui::{ScrollArea, TextEdit};
        let t = self.t;
        let plan = &self.plans[self.selected];
        let cues = plan.cues();
        if cues.is_empty() {
            return;
        }
        let form = &mut self.narration.request;
        let mut translated = !form.language.is_empty();
        if ui.checkbox(&mut translated, "Translate captions").changed() {
            form.language = if translated {
                "es".into()
            } else {
                String::new()
            };
            form.captions = if translated {
                vec![String::new(); cues.len()]
            } else {
                vec![]
            };
        }
        if !translated {
            return;
        }
        let mut draft = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(heading("Language code", 13., t.text));
            ui.add(
                TextEdit::singleline(&mut form.language)
                    .desired_width(77.)
                    .char_limit(8),
            );
            ui.label(label("For example es, fr or pt-BR", 13., t.dim));
            if self.agent != "rules" {
                draft = ui
                    .add_enabled_ui(render_farm::edition::valid_language(&form.language), |ui| {
                        button(
                            ui,
                            t,
                            "Draft with agent",
                            Some(Icon::Agent),
                            Kind::Secondary,
                        )
                        .clicked()
                    })
                    .inner;
            }
        });
        ui.label(label("Review each translation before exporting. Add your own translated recording above to include a dub.", 13., t.muted));
        ScrollArea::vertical()
            .max_height((ui.ctx().content_rect().height() - 500.).clamp(96., 255.))
            .show(ui, |ui| {
                for (cue, line) in cues.iter().zip(&mut form.captions) {
                    ui.horizontal(|ui| {
                        ui.label(label(format!("{:.2} s", cue.at_s), 12., t.dim));
                        ui.label(label(&cue.text, 13., t.text));
                    });
                    ui.add(
                        TextEdit::singleline(line)
                            .hint_text("Translated caption")
                            .desired_width(f32::INFINITY)
                            .char_limit(240),
                    );
                }
            });
        if draft {
            let Some(p) = self.project.clone() else {
                return;
            };
            let id = self.agent.clone();
            let language = form.language.clone();
            let plan = plan.clone();
            self.start(Busy::Style, "Drafting translated captions");
            let manager = self.manager.clone();
            self.bus.do_work("The agent did not provide every translated line. Edit the captions here or choose another agent.", move |bus| {
                let agent = if id == "mock" {
                    acp_client::Agent::new("mock", "Scripted agent", mcp_hub::sibling("mock-agent")?, vec![])
                } else {
                    acp_client::resolve(&id)?
                };
                let lines = mcp_hub::translate(
                    &manager,
                    mcp_hub::Translation {
                        project: &p,
                        agent: &agent,
                        binary: &mcp_hub::sibling("cutroom-mcp")?,
                        language: &language,
                        plan: &plan,
                    },
                    |event| {
                        bus.send(Message::Agent(event));
                        false
                    },
                )?;
                bus.send(Message::Translated(lines));
                Ok(())
            });
        }
    }
}

#[test]
fn choosing_another_recording_revokes_consent() {
    let mut dialog = Narration::default();
    dialog.select("one.wav".into());
    assert!(!dialog.request.recording.as_ref().unwrap().consent);
    dialog.request.recording.as_mut().unwrap().consent = true;
    dialog.select("two.wav".into());
    assert!(!dialog.request.recording.as_ref().unwrap().consent);
}
