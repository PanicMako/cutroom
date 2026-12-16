use crate::app::{Busy, Studio};
use egui::{
    Align, Align2, Color32, Frame, Layout, Margin, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    vec2,
};
use mcp_hub::Action;
use ui_kit::*;

pub(crate) fn beat_name(role: planner::Role) -> &'static str {
    use planner::Role::*;
    match role {
        Hook => "Hook",
        Setup => "Setup",
        Problem => "Problem",
        Solution => "Solution",
        Demo => "Demo",
        Proof => "Proof",
        Cta => "Call to action",
        Outro => "Ending",
        Other => "Scene",
    }
}

impl Studio {
    pub fn studio(&mut self, ui: &mut Ui) {
        let t = self.t;
        if self.project.is_none() || self.busy == Some(Busy::Index) {
            self.empty(ui);
            return;
        }
        egui::Panel::bottom("studio-footer")
            .exact_size(44.)
            .frame(
                Frame::NONE
                    .fill(t.panel)
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if self.step > 0
                        && button(ui, t, "Back", Some(Icon::Back), Kind::Ghost).clicked()
                    {
                        self.step -= 1;
                    }
                    if self.busy.is_some() {
                        ui.spinner();
                        ui.scope(|ui| {
                            ui.set_max_width((ui.available_width() - 200.).max(80.));
                            ui.add(
                                egui::Label::new(label(&self.progress.0, 13., t.muted)).truncate(),
                            );
                        });
                    } else if self.step == 4
                        && let Some(p) = &self.project
                    {
                        if button(ui, t, "Show project", Some(Icon::Folder), Kind::Ghost)
                            .on_hover_text(p.root.display().to_string())
                            .clicked()
                        {
                            self.reveal(p.root.clone());
                        }
                    } else {
                        ui.label(label(
                            match self.step {
                                0 => "Original files stay untouched",
                                1 => "Review before rendering",
                                2 => "Edit any beat before approval",
                                3 => "Preview quality",
                                _ => "Full resolution from originals",
                            },
                            12.,
                            t.dim,
                        ));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let copy = match self.step {
                            0 => "Continue to brief",
                            1 => "Plan versions",
                            2 => "Approve and preview",
                            3 => "Choose export",
                            _ if self.report.is_some() => "Show exports",
                            _ => "Export movies",
                        };
                        ui.add_enabled_ui(
                            self.busy.is_none() && (self.step < 3 || self.approved),
                            |ui| {
                                if button(
                                    ui,
                                    t,
                                    copy,
                                    Some(if self.step == 4 {
                                        Icon::Export
                                    } else {
                                        Icon::Arrow
                                    }),
                                    Kind::Primary,
                                )
                                .clicked()
                                {
                                    self.status.clear();
                                    match self.step {
                                        0 => self.step = 1,
                                        1 => self.submit(Action::Storyboard),
                                        2 => self.submit(Action::Preview),
                                        3 => self.step = 4,
                                        _ if self.report.is_some() => self.show_exports(),
                                        _ => self.submit(Action::Export),
                                    }
                                }
                            },
                        );
                    });
                });
            });
        let margin = 12;
        Frame::NONE
            .inner_margin(Margin::same(margin))
            .show(ui, |ui| {
                if self.step == 0 {
                    self.footage(ui);
                    return;
                }
                if self.step == 2 {
                    self.versions(ui);
                    return;
                }
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt(("step", self.step))
                    .show(ui, |ui| match self.step {
                        1 => {
                            ui.add_enabled_ui(self.busy.is_none(), |ui| self.brief(ui));
                        }
                        3 => self.review(ui),
                        _ => self.export(ui),
                    });
            });
    }
    fn review(&mut self, ui: &mut Ui) {
        let t = self.t;
        let Some(root) = self.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        if self.plans.is_empty() {
            return;
        }
        let compare = self.player.compare && self.plans.len() > 1;
        ui.horizontal(|ui| {
            ui.label(heading("Review cuts", 16., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.plans.len() > 1 && choice(ui, t, "Compare", compare) {
                    self.player.compare = !compare;
                }
                if self.pro && ghost(ui, t, "Open in Video") {
                    if self.available.contains(&1) {
                        self.switch(1);
                        self.open_editor();
                    } else {
                        self.store.missing = vec![craft_adapter::App::Video];
                        self.dialog = Some(crate::app::Dialog::Needs);
                    }
                }
            });
        });
        self.player.second = self.player.second.min(self.plans.len() - 1);
        if self.player.second == self.selected && self.plans.len() > 1 {
            self.player.second = usize::from(self.selected == 0);
        }
        let building = self.busy == Some(Busy::Render);
        ui.horizontal_wrapped(|ui| {
            for (i, p) in self.plans.iter().enumerate() {
                let ready = !building || self.ready.contains(&p.id);
                let detail = if ready {
                    duration(p.duration())
                } else {
                    "Rendering…".into()
                };
                if ui
                    .add_enabled_ui(ready, |ui| {
                        choice(
                            ui,
                            t,
                            &format!("{}  ·  {}", p.id.to_uppercase(), detail),
                            i == self.selected,
                        )
                    })
                    .inner
                {
                    if i == self.player.second {
                        self.player.second = self.selected;
                    }
                    self.selected = i;
                }
            }
        });
        self.review_tools(ui);
        let length = self.plans[self.selected].duration();
        self.player.update(length);
        self.player.time = self.player.time.clamp(0., length);
        if self.player.playing {
            ui.ctx().request_repaint();
        }
        let slots = if compare { 2 } else { 1 };
        let w = ((ui.available_width() - 12. * (slots - 1) as f32) / slots as f32).min(800.);
        ui.horizontal_top(|ui| {
            for slot in 0..slots {
                let id = if slot == 0 {
                    self.selected
                } else {
                    self.player.second
                };
                let plan = &self.plans[id];
                let ready = !building || self.ready.contains(&plan.id);
                if ready {
                    self.player.request(
                        &self.bus,
                        slot,
                        id,
                        root.join(format!("renders/previews/{}.mp4", plan.id)),
                        plan.duration(),
                    );
                }
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.label(heading(
                        format!("{}  /  {}", plan.id.to_uppercase(), plan.strategy.title()),
                        14.,
                        t.text,
                    ));
                    let (r, resp) = ui.allocate_exact_size(vec2(w, w * 9. / 16.), Sense::click());
                    ui.painter().rect_filled(r, 0, t.monitor);
                    if ready && let Some(tex) = &self.player.frames[slot] {
                        image(ui, tex, r, 0);
                    } else {
                        ui.painter().text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            if ready {
                                "Loading preview…"
                            } else {
                                "Rendering preview…"
                            },
                            regular(14.),
                            Color32::LIGHT_GRAY,
                        );
                    }
                    if resp.clicked() {
                        self.player.playing = !self.player.playing;
                    }
                    if slot == 1 {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(label("Compare with", 12., t.dim));
                            for (n, alt) in self.plans.iter().enumerate() {
                                if n != self.selected
                                    && choice(ui, t, &alt.id.to_uppercase(), n == id)
                                {
                                    self.player.second = n;
                                }
                            }
                        });
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            if button(
                ui,
                t,
                if self.player.playing { "Pause" } else { "Play" },
                Some(if self.player.playing {
                    Icon::Pause
                } else {
                    Icon::Play
                }),
                Kind::Ghost,
            )
            .on_hover_text("Play or pause · Space")
            .clicked()
            {
                self.player.playing = !self.player.playing;
            }
            ui.label(label(
                format!(
                    "{} / {}",
                    crate::workspace::timecode(self.player.time),
                    crate::workspace::timecode(length)
                ),
                12.,
                t.muted,
            ));
            ui.spacing_mut().slider_width = (ui.available_width() - 98.).max(100.);
            let mut time = self.player.time;
            if ui
                .add(egui::Slider::new(&mut time, 0.0..=length).show_value(false))
                .accessible_name("Comparison playhead in seconds")
                .changed()
            {
                self.player.seek(time);
            }
            if choice(
                ui,
                t,
                if self.player.muted { "Unmute" } else { "Mute" },
                self.player.muted,
            ) {
                self.player.muted = !self.player.muted;
            }
        });
        let plan = &self.plans[self.selected];
        let (timeline, seek) =
            ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::click_and_drag());
        for (i, (at, b)) in plan.timeline().enumerate() {
            let r = Rect::from_min_size(
                timeline.min + vec2((at / length) as f32 * timeline.width(), 0.),
                vec2((b.duration_s / length) as f32 * timeline.width() - 2., 36.),
            );
            ui.painter()
                .rect_filled(r, 3, if i % 2 == 0 { t.selected } else { t.card });
            let name = beat_name(b.role);
            let text = ui.painter().layout_no_wrap(name.into(), bold(12.), t.text);
            if text.size().x + 8. <= r.width() {
                ui.painter()
                    .galley(r.center() - text.size() * 0.5, text, t.text);
            } else if r.width() > 20. {
                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    (i + 1).to_string(),
                    bold(12.),
                    t.text,
                );
            }
            if seek.hover_pos().is_some_and(|pos| r.contains(pos)) {
                seek.clone().on_hover_text(format!(
                    "{name}  ·  {} to {}",
                    duration(at),
                    duration(at + b.duration_s)
                ));
            }
        }
        let x = timeline.left() + timeline.width() * (self.player.time / length) as f32;
        ui.painter()
            .vline(x, timeline.y_range(), Stroke::new(2., t.accent));
        if let Some(at) = seek.interact_pointer_pos() {
            self.player
                .seek(length * ((at.x - timeline.left()) / timeline.width()).clamp(0., 1.) as f64);
        }
        self.review_comment(ui, length);
    }
    /// Show the planned framing on a cached source thumbnail. This is a
    /// composition guide, never a claim that graphics have already rendered.
    fn framing_guide(&self, ui: &mut Ui, full: bool) {
        use planner::Aspect;
        let t = self.t;
        let Some(plan) = self.plans.get(self.selected) else {
            return;
        };
        let source = plan
            .beats
            .iter()
            .flat_map(|beat| &beat.clips)
            .filter(|c| c.picture() && c.track != planner::Track::Overlay)
            .find_map(|c| {
                let media = self.lib.media.iter().find(|m| m.id == c.media_id)?;
                Some((c, media, self.pictures.get(&c.media_id)?))
            });
        let Some((clip, media, tex)) = source else {
            return;
        };
        let mut formats = vec![plan.target.aspect];
        if full {
            formats.extend(
                [Aspect::Wide, Aspect::Portrait, Aspect::Square]
                    .into_iter()
                    .filter(|&a| a != plan.target.aspect),
            );
        }
        let sizes: Vec<_> = formats.iter().map(|a| a.dimensions(false)).collect();
        let ratio: f32 = sizes.iter().map(|(w, h)| *w as f32 / *h as f32).sum();
        let height =
            ((ui.available_width() - 32. - 8. * formats.len() as f32) / ratio).clamp(72., 156.);
        let native = (media.probe.width.max(1), media.probe.height.max(1));
        let mut sample = clip.clone();
        sample.out_s = sample.out_s.min(sample.in_s + clip.speed / plan.target.fps);
        ui.label(heading("Framing guide", 14., t.text));
        Frame::NONE.fill(t.panel).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                for (&aspect, &(w, h)) in formats.iter().zip(&sizes) {
                    let s = height / h as f32;
                    ui.vertical(|ui| {
                        ui.set_width(w as f32 * s);
                        let (r, res) =
                            ui.allocate_exact_size(vec2(w as f32 * s, height), Sense::hover());
                        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                        p.rect_filled(r, 0, t.monitor);
                        if let Some(key) = render_farm::framing::keys(
                            &media.visual,
                            &sample,
                            (w, h),
                            native,
                            plan.target.fps,
                        )
                        .first()
                        {
                            let center = r.min + vec2(key.x as f32, key.y as f32) * s;
                            let size = vec2(native.0 as f32, native.1 as f32)
                                * s
                                * (key.scale as f32 / 100.);
                            p.image(
                                tex.id(),
                                Rect::from_center_size(center, size),
                                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                Color32::WHITE,
                            );
                        }
                        res.on_hover_text(format!("{}   ·   {w} × {h}", media.name()));
                        ui.horizontal(|ui| {
                            ui.label(heading(aspect.slug().replace('x', ":"), 12., t.text));
                            if r.width() > 136. {
                                ui.label(label(format!("{w} × {h}"), 11., t.dim));
                            }
                        });
                    });
                }
                if ui.available_width() > 174. {
                    ui.add_space(4.);
                    ui.vertical(|ui| {
                        ui.label(heading(plan.strategy.title(), 13., t.text));
                        ui.label(label(
                            format!(
                                "{}  ·  {:.0} LUFS",
                                crate::workspace::timecode(plan.duration()),
                                plan.target.loudness_lufs
                            ),
                            12.,
                            t.dim,
                        ));
                        ui.add_space(4.);
                        ui.label(label(
                            "Source thumbnail only. Captions and graphics appear in your movies.",
                            12.,
                            t.muted,
                        ));
                    });
                }
            });
        });
    }

    fn export(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(heading(
            if self.report.is_some() {
                "Your exports are ready"
            } else {
                "Export your cuts"
            },
            16.,
            t.text,
        ));
        let finished = self.report.is_some();
        ui.label(label(
            if finished {
                "Watch a finished cut, copy its post or select a cover to edit it."
            } else {
                "Original media will be used for the finished movies."
            },
            14.,
            t.muted,
        ));
        let full = self
            .report
            .as_ref()
            .map_or(self.brief.full_pack, |r| r.pack.full);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!finished && self.busy.is_none(), |ui| {
                ui.checkbox(&mut self.brief.full_pack, "Full export pack");
            });
            if full {
                for name in ["16:9", "9:16", "1:1"] {
                    pill(ui, name, t.muted);
                }
                ui.label(label("Subject-aware framing", 12., t.dim));
            } else {
                ui.label(label("Main format only", 12., t.muted));
            }
        });
        if !self.plans.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(label("Save the look of", 13., t.dim));
                for (n, version) in self.plans.iter().enumerate() {
                    if choice(ui, t, &version.id.to_uppercase(), self.selected == n) {
                        self.selected = n;
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if button(ui, t, "Save as template", Some(Icon::Plus), Kind::Secondary).clicked() {
                self.begin_save(crate::creative::SaveAs::Template);
            }
            if ghost(ui, t, "Save series kit") {
                self.begin_save(crate::creative::SaveAs::Series);
            }
            if finished
                && button(ui, t, "Add narration", Some(Icon::Sound), Kind::Secondary).clicked()
            {
                self.narration = Default::default();
                self.dialog = Some(crate::app::Dialog::Narration);
            }
            if finished
                && button(
                    ui,
                    t,
                    "Show publishing copy",
                    Some(Icon::File),
                    Kind::Secondary,
                )
                .clicked()
            {
                self.show_exports();
            }
        });
        if !finished {
            ui.add_space(4.);
            self.framing_guide(ui, self.brief.full_pack);
        }
        if finished && self.covers.len() == 3 {
            let width = ((ui.available_width() - 18.) / 3.).min(320.);
            let mut chosen = None;
            ui.horizontal(|ui| {
                for (index, tex) in self.covers.iter().enumerate() {
                    let (r, click) =
                        ui.allocate_exact_size(vec2(width, width * 9. / 16.), Sense::click());
                    image(ui, tex, r, 0);
                    if click.hovered() {
                        ui.painter().rect_stroke(
                            r,
                            3,
                            Stroke::new(2., t.strong),
                            StrokeKind::Inside,
                        );
                    }
                    if click
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!("Edit cover {} in Photo", index + 1))
                        .clicked()
                    {
                        chosen = Some(index);
                    }
                }
            });
            if let Some(i) = chosen {
                self.editors.cover = i;
                self.switch(3);
            }
        }
        ui.add_space(8.);
        ui.label(heading("Delivery", 14., t.text));
        Frame::NONE.fill(t.panel).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for plan in &self.plans {
                let (w, h) = plan.target.aspect.dimensions(false);
                ui.horizontal(|ui| {
                    pill(ui, &plan.id.to_uppercase(), t.strong);
                    ui.label(heading(plan.strategy.title(), 13., t.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(label(
                            format!(
                                "{}    ·    {w} × {h}    ·    {:.0} LUFS",
                                duration(plan.duration()),
                                plan.target.loudness_lufs
                            ),
                            13.,
                            t.muted,
                        ));
                    });
                });
                line(ui, t);
            }
            ui.label(label(
                "H.264 + AAC   /   Burned captions   /   SRT and WebVTT   /   3 thumbnails",
                13.,
                t.muted,
            ));
            ui.label(label(
                "Title, description, hashtags and chapter markers for each version",
                13.,
                t.muted,
            ));
            if !self.available.contains(&3) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(label(
                        "Video will save stills for the covers.",
                        13.,
                        t.muted,
                    ));
                    if ghost(ui, t, "Add Photo for editable covers") {
                        self.require(&[craft_adapter::App::Photo]);
                    }
                });
            }
            if !self.available.contains(&4) {
                ui.label(label(
                    "Video will mix music and sound effects on the timeline.",
                    13.,
                    t.muted,
                ));
            }
        });
        if let Some(p) = &self.project {
            ui.add_space(8.);
            ui.label(heading("Project location", 14., t.text));
            ui.add(
                egui::Label::new(label(crate::projects::display_path(&p.root), 12., t.dim))
                    .truncate(),
            )
            .on_hover_text(p.root.display().to_string());
        }
    }
}
