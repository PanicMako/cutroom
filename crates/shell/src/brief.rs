use crate::{
    app::{Dialog, Studio},
    creative::SaveAs,
    worker::Picker,
};
use egui::{Align, Align2, Layout, Sense, Ui, vec2};
use planner::{Aspect, Audience, Builtin, Goal, Loudness, MissingShot, Platform, Tone};
use ui_kit::*;

/// Keep the approved brief available while the creator tries different
/// settings. A preference update (for example rating a cut) must not
/// silently change the StyleCard used to produce an existing edit.
pub struct Planned {
    brief: planner::Brief,
    style: usize,
    blend: Option<usize>,
    percent: u8,
}

pub fn row_title(ui: &mut Ui, t: Palette, title: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(88., 26.), Sense::hover());
    ui.painter().text(
        r.left_center(),
        Align2::LEFT_CENTER,
        title,
        bold(13.),
        t.text,
    );
}
pub fn options<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: Palette,
    title: &str,
    choices: &[T],
    value: &mut T,
    name: impl Fn(T) -> &'static str,
) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4., 4.);
        row_title(ui, t, title);
        for &item in choices {
            if choice(ui, t, name(item), *value == item) {
                *value = item;
                changed = true;
            }
        }
    });
    changed
}

impl Studio {
    pub fn remember_brief(&mut self) {
        self.planned = (!self.plans.is_empty()).then(|| Planned {
            brief: self.brief.clone(),
            style: self.style,
            blend: self.creative.blend,
            percent: self.creative.percent,
        });
    }
    pub fn revised_brief(&self) -> bool {
        self.planned.as_ref().is_some_and(|p| {
            !self.brief.same_story(&p.brief)
                || self.style != p.style
                || self.creative.blend != p.blend
                || (p.blend.is_some() && self.creative.percent != p.percent)
        })
    }
    pub fn restore_brief(&mut self) {
        if let Some(p) = &self.planned {
            let full_pack = self.brief.full_pack;
            self.brief = p.brief.clone();
            self.brief.full_pack = full_pack;
            self.style = p.style;
            self.creative.blend = p.blend;
            self.creative.percent = p.percent;
            self.creative.preview = None;
            self.status.clear();
        }
    }
    pub fn brief_summary(&self) -> String {
        let b = &self.brief;
        format!(
            "{} for {}. {} tone. {} audience. Goal is to {}.",
            b.template.as_ref().map_or(b.builtin.label(), |s| &s.name),
            b.platform.label(),
            b.tone.label(),
            b.audience.label(),
            b.goal.label().to_lowercase()
        )
    }
    pub fn brief(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal(|ui| {
            ui.label(heading("Set the brief", 16., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = &mut self.brief.versions;
                ui.spacing_mut().item_spacing.x = 4.;
                if ui
                    .add_enabled_ui(*count < 10, |ui| {
                        named_button(ui, t, "+", None, Kind::Chip, "Make one more version")
                            .on_hover_text("Make one more version")
                    })
                    .inner
                    .clicked()
                {
                    *count += 1;
                }
                ui.add(egui::DragValue::new(count).range(1..=10))
                    .on_hover_text("Enter a number from 1 to 10");
                if ui
                    .add_enabled_ui(*count > 1, |ui| {
                        named_button(ui, t, "−", None, Kind::Chip, "Make one fewer version")
                            .on_hover_text("Make one fewer version")
                    })
                    .inner
                    .clicked()
                {
                    *count -= 1;
                }
                ui.add_space(5.);
                ui.label(label("Versions", 13., t.muted));
            });
        });
        if self.revised_brief() {
            ui.horizontal_wrapped(|ui| {
                ui.label(label(
                    "Plan versions again to apply your changes.",
                    14.,
                    t.strong,
                ));
                if ghost(ui, t, "Restore previous brief") {
                    self.restore_brief();
                }
            });
        } else {
            ui.label(label(
                "Choose a direction. You can adjust the shots in each storyboard.",
                14.,
                t.muted,
            ));
        }
        ui.horizontal_wrapped(|ui| {
            for (title, glyph, dialog) in [
                ("Script", Icon::File, Dialog::Script),
                ("Hook lab", Icon::Play, Dialog::Hooks),
                ("Brand kit", Icon::Photo, Dialog::Brand),
                ("Style library", Icon::Motion, Dialog::Styles),
                ("My templates", Icon::Folder, Dialog::Library),
            ] {
                if button(ui, t, title, Some(glyph), Kind::Secondary).clicked() {
                    if dialog == Dialog::Script {
                        self.creative.script = self
                            .lib
                            .lines
                            .iter()
                            .map(|l| l.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        self.creative.use_suggestion = false;
                    }
                    self.dialog = Some(dialog);
                }
            }
        });
        if let Some(h) = &self.brief.hook {
            let title = h.title.clone();
            ui.horizontal_wrapped(|ui| {
                pill(ui, "3 s opening", t.strong);
                ui.label(label(&title, 13., t.muted));
                if ghost(ui, t, "Remove opening") {
                    self.brief.hook = None;
                }
            });
        }
        if let Some(series) = self.brief.series.as_ref() {
            let name = series.name.clone();
            ui.horizontal_wrapped(|ui| {
                pill(ui, "Series locked", t.strong);
                ui.label(label(name, 13., t.muted));
                if ghost(ui, t, "Unlock") {
                    self.brief.series = None;
                }
            });
        }
        card(t, 12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4., 4.);
                row_title(ui, t, "Template");
                for &builtin in Builtin::ALL {
                    if choice(
                        ui,
                        t,
                        builtin.label(),
                        self.brief.builtin == builtin && self.brief.template.is_none(),
                    ) {
                        builtin.apply(&mut self.brief);
                    }
                }
                if let Some(saved) = &self.brief.template {
                    pill(ui, &saved.name, t.strong);
                }
            });
            line(ui, t);
            let b = &mut self.brief;
            if options(
                ui,
                t,
                "Platform",
                Platform::ALL,
                &mut b.platform,
                Platform::label,
            ) {
                b.set_platform(b.platform);
            }
            options(ui, t, "Tone", Tone::ALL, &mut b.tone, Tone::label);
            options(
                ui,
                t,
                "Audience",
                Audience::ALL,
                &mut b.audience,
                Audience::label,
            );
            options(ui, t, "Goal", Goal::ALL, &mut b.goal, Goal::label);
            ui.horizontal_wrapped(|ui| {
                row_title(ui, t, "Length");
                for (text, length) in [
                    ("Auto", None),
                    ("15 sec", Some(15.)),
                    ("30 sec", Some(30.)),
                    ("60 sec", Some(60.)),
                ] {
                    if choice(ui, t, text, b.duration_s == length) {
                        b.duration_s = length;
                    }
                }
                ui.add_enabled_ui(b.series.is_none(), |ui| {
                    ui.checkbox(&mut b.beat_sync, "Cut on beats");
                });
            });
            if self.pro {
                line(ui, t);
                ui.horizontal(|ui| {
                    row_title(ui, t, "Main title");
                    ui.add(
                        egui::TextEdit::singleline(&mut b.title)
                            .hint_text("Use the opening line")
                            .char_limit(80),
                    );
                });
                options(
                    ui,
                    t,
                    "Main frame",
                    &[Aspect::Wide, Aspect::Portrait, Aspect::Square, Aspect::Feed],
                    &mut b.aspect,
                    |a| match a {
                        Aspect::Wide => "16:9",
                        Aspect::Portrait => "9:16",
                        Aspect::Square => "1:1",
                        Aspect::Feed => "4:5",
                    },
                );
                ui.horizontal_wrapped(|ui| {
                    row_title(ui, t, "Loudness");
                    for preset in [Loudness::Streaming, Loudness::Social, Loudness::Broadcast] {
                        let text = format!("{}  ·  {:.0} LUFS", preset.label(), preset.lufs());
                        if choice(ui, t, &text, b.loudness_lufs == preset.lufs()) {
                            b.loudness_lufs = preset.lufs();
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    row_title(ui, t, "Sound");
                    ui.checkbox(&mut b.auto_duck, "Lower music under speech");
                    ui.checkbox(&mut b.screen_polish, "Polish screen recordings");
                });
            }
        });
        card(t, 12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                row_title(ui, t, "Style");
                for (i, c) in self.cards.iter().enumerate() {
                    if choice(ui, t, &c.name, i == self.style) {
                        self.style = i;
                        if self.creative.blend == Some(i) {
                            self.creative.blend = None;
                        }
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                row_title(ui, t, "Strength");
                ui.add(egui::Slider::new(&mut self.brief.strength, 0.0..=1.0).show_value(false));
                ui.label(label(format!("{:.0}%", self.brief.strength * 100.), 13., t.muted));
                let blend = self.creative.blend.is_some();
                if choice(ui, t, if blend { "Edit blend" } else { "Blend styles" }, blend) {
                    self.dialog = Some(Dialog::Styles);
                }
                if button(ui, t, "Learn from file", Some(Icon::Plus), Kind::Ghost)
                    .on_hover_text("Only derived style metrics are saved. Reference content stays out of the edit.")
                    .clicked()
                {
                    self.bus.pick(Picker::Style);
                }
            });
        });
        if self.lib.missing().next().is_some() {
            card(t, 12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for l in self.lib.missing() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(heading(
                            format!("Line {} needs footage", l.number),
                            13.,
                            t.warning,
                        ));
                        ui.label(label(&l.text, 13., t.muted));
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (title, mode) in [
                            ("Make a motion graphic", MissingShot::Graphic),
                            ("Shoot it", MissingShot::Shoot),
                            ("Skip", MissingShot::Skip),
                        ] {
                            if choice(ui, t, title, self.brief.missing_choice(l.number) == mode) {
                                self.brief.missing_lines.insert(l.number, mode);
                            }
                        }
                    });
                    if self.brief.missing_choice(l.number) == MissingShot::Shoot {
                        ui.label(label(
                            "A placeholder marks this shot until you record it.",
                            12.,
                            t.dim,
                        ));
                    }
                }
            });
        }
    }
    pub fn library_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(label(
            "Apply a saved look or rebuild a previous structure with this project's shots.",
            13.,
            t.muted,
        ));
        let mut template = None;
        let mut series = None;
        let mut brand = None;
        let saved = &self.creative.saved;
        egui::ScrollArea::vertical()
            .max_height(355.)
            .show(ui, |ui| {
                ui.label(heading("Templates", 14., t.text));
                if saved.templates.is_empty() {
                    ui.label(label(
                        "Choose Save as template on a finished version to reuse it here.",
                        13.,
                        t.dim,
                    ));
                }
                for item in &saved.templates {
                    ui.horizontal(|ui| {
                        if choice(
                            ui,
                            t,
                            &item.name,
                            self.brief.template.as_ref() == Some(item),
                        ) {
                            template = Some(item.clone());
                        }
                        ui.label(label(
                            format!(
                                "{} beats  ·  {}",
                                item.beats.len(),
                                duration(item.duration())
                            ),
                            12.,
                            t.dim,
                        ));
                    });
                }
                line(ui, t);
                ui.label(heading("Series kits", 14., t.text));
                if saved.series.is_empty() {
                    ui.label(label(
                        "Save a series kit to lock the look and pacing of future episodes.",
                        13.,
                        t.dim,
                    ));
                }
                for item in &saved.series {
                    if choice(ui, t, &item.name, self.brief.series.as_ref() == Some(item)) {
                        series = Some(item.clone());
                    }
                }
                line(ui, t);
                ui.label(heading("Brand kits", 14., t.text));
                for item in &saved.brands {
                    if choice(ui, t, &item.name, self.brief.look() == item) {
                        brand = Some(item.clone());
                    }
                }
            });
        if let Some(item) = template
            && item.apply(&mut self.brief).is_ok()
        {
            self.brief.series = None;
            if let Some(card) = item.style {
                self.select_card(card);
            }
            self.note("The first version will use the saved template with your current footage.");
            self.dialog = None;
        }
        if let Some(item) = series {
            self.brief.beat_sync = item.beat_sync;
            self.brief.brand = item.brand.clone();
            self.brief.series = Some(item);
            self.dialog = None;
        }
        if let Some(kit) = brand {
            self.brief.series = None;
            self.brief.brand = kit;
            self.dialog = None;
        }
        ui.horizontal(|ui| {
            if ghost(ui, t, "Save brand kit") {
                self.begin_save(SaveAs::Brand);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action(ui, t, "Done") {
                    self.dialog = None;
                }
            });
        });
    }
}
