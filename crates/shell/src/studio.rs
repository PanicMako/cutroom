use crate::{
    app::{Busy, Studio},
    worker::Picker,
};
use egui::{
    Align, Align2, Color32, Frame, Layout, Margin, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use mcp_hub::Action;
use media_brain::Bin;
use ui_kit::*;
impl Studio {
    pub fn studio(&mut self, ui: &mut Ui) {
        let t = self.t;
        let root = ui.available_rect_before_wrap();
        if self.project.is_none() || self.busy == Some(Busy::Index) {
            self.empty(ui);
            return;
        }
        egui::Panel::bottom("studio-footer")
            .exact_size(65.)
            .frame(
                Frame::NONE
                    .fill(t.bg)
                    .inner_margin(Margin::symmetric(26, 0)),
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
                        ui.label(label(&self.progress.0, 13., t.muted));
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
                                        _ if self.report.is_some() => self.reveal(
                                            self.project
                                                .as_ref()
                                                .unwrap()
                                                .root
                                                .join("renders/final"),
                                        ),
                                        _ => self.submit(Action::Export),
                                    }
                                }
                            },
                        );
                    });
                });
            });
        let margin = if root.width() > 840. { 30 } else { 20 };
        Frame::NONE
            .inner_margin(Margin::symmetric(margin, 20))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .id_salt(("step", self.step))
                    .show(ui, |ui| match self.step {
                        0 => self.footage(ui),
                        1 => {
                            ui.add_enabled_ui(self.busy.is_none(), |ui| self.brief(ui));
                        }
                        2 => self.versions(ui),
                        3 => self.review(ui),
                        _ => self.export(ui),
                    });
            });
    }
    fn empty(&mut self, ui: &mut Ui) {
        let t = self.t;
        let screen = ui.max_rect();
        let w = (screen.width() - 84.).clamp(520., 936.);
        let pad = (screen.width() - w) * 0.5;
        let x = screen.left() + pad;
        let y = screen.top() + ((screen.height() - 560.) * 0.25).clamp(25., 65.);
        let drop = Rect::from_min_size(
            pos2(x, y + 62.),
            vec2(
                w,
                (screen.height() - y + screen.top() - 220.).clamp(292., 424.),
            ),
        );
        let c = drop.center();
        let painter = ui.painter().clone();
        painter.text(
            pos2(x, y + 16.),
            Align2::LEFT_CENTER,
            "Start an edit",
            bold(28.),
            t.text,
        );
        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    pos2(drop.right() - 220., y),
                    vec2(220., 36.),
                ))
                .layout(Layout::right_to_left(Align::Center)),
        );
        if button(
            &mut right,
            t,
            "Open project",
            Some(Icon::Folder),
            Kind::Secondary,
        )
        .clicked()
        {
            self.bus.pick(Picker::Open);
        }
        let hovered = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        painter.rect_filled(drop, 30, if hovered { t.selected } else { t.panel });
        // A soft pool of accent light keeps the drop target visible on wide displays.
        let glow = drop.shrink(2.);
        let tint = if hovered { t.selected } else { t.panel };
        let spread = vec2((drop.width() * 0.45).min(330.), drop.height() * 0.47);
        for step in (1..=36).rev() {
            let r = step as f32 / 36.;
            painter.add(egui::epaint::EllipseShape::filled(
                glow.center() - vec2(0., 8.),
                spread * r,
                tint.lerp_to_gamma(t.strong, (1. - r).powi(2) * 0.125),
            ));
        }
        let outline = drop.shrink(1.);
        let points = rounded(outline, 30.);
        painter.extend(egui::Shape::dashed_line(
            &points,
            Stroke::new(
                1.3,
                if hovered {
                    t.strong
                } else {
                    t.edge.lerp_to_gamma(t.dim, 0.42)
                },
            ),
            6.,
            6.,
        ));
        if self.busy == Some(Busy::Index) {
            ui.put(
                Rect::from_center_size(c - vec2(0., 66.), vec2(38., 38.)),
                egui::Spinner::new().color(t.strong),
            );
            painter.text(
                c - vec2(0., 8.),
                Align2::CENTER_CENTER,
                "Indexing footage",
                bold(23.),
                t.text,
            );
            painter.text(
                c + vec2(0., 29.),
                Align2::CENTER_CENTER,
                &self.progress.0,
                regular(14.),
                t.muted,
            );
            let bar = Rect::from_center_size(c + vec2(0., 69.), vec2(w.min(430.) - 44., 6.));
            painter.rect_filled(bar, 4, t.edge);
            painter.rect_filled(
                Rect::from_min_size(bar.min, vec2(bar.width() * self.progress.1, 6.)),
                4,
                t.accent,
            );
            return;
        }
        illustration(ui, c - vec2(0., 83.), t);
        painter.text(
            c + vec2(0., 4.),
            Align2::CENTER_CENTER,
            if hovered {
                "Release to add footage"
            } else {
                "Drop your footage here"
            },
            bold(24.),
            t.text,
        );
        painter.text(
            c + vec2(0., 40.),
            Align2::CENTER_CENTER,
            "Video, audio, photos and an optional script",
            regular(14.),
            t.muted,
        );
        let mut buttons = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_center_size(c + vec2(0., 95.), vec2(284., 38.)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        if button(
            &mut buttons,
            t,
            "Choose files",
            Some(Icon::File),
            Kind::Primary,
        )
        .clicked()
        {
            self.bus.pick(Picker::Files);
        }
        if button(
            &mut buttons,
            t,
            "Choose folder",
            Some(Icon::Folder),
            Kind::Secondary,
        )
        .clicked()
        {
            self.bus.pick(Picker::Folder);
        }
        let demo = Rect::from_min_size(pos2(x, drop.bottom() + 24.), vec2(w, 90.));
        painter.rect(
            demo,
            24,
            t.card,
            Stroke::new(1., t.edge),
            StrokeKind::Inside,
        );
        let thumb = Rect::from_min_size(demo.min + vec2(14., 14.), vec2(110., 62.));
        painter.rect_filled(thumb, 15, rgb("13273D"));
        painter.circle_filled(thumb.center() - vec2(0., 4.), 16., rgb("FFCA47"));
        for n in 0..4 {
            let y = thumb.center().y + n as f32 * 4.;
            painter.line_segment(
                [
                    pos2(thumb.center().x - 20., y),
                    pos2(thumb.center().x + 20., y),
                ],
                Stroke::new(2., rgb("13273D")),
            );
        }
        let title = pos2(thumb.right() + 20., demo.center().y - 12.);
        painter.text(
            title,
            Align2::LEFT_CENTER,
            "Try a sample project",
            bold(15.),
            t.text,
        );
        painter.text(
            title + vec2(0., 25.),
            Align2::LEFT_CENTER,
            if w > 750. {
                "Edit a product launch with eleven clips and a short script."
            } else {
                "A product launch with a short script."
            },
            regular(13.),
            t.muted,
        );
        let mut open = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(demo.shrink2(vec2(20., 5.)))
                .layout(Layout::right_to_left(Align::Center)),
        );
        if button(&mut open, t, "Try demo", Some(Icon::Play), Kind::Secondary).clicked() {
            self.import(vec![
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../fixtures/launch-demo"),
            ]);
        }
    }
    fn footage(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal(|ui| {
            ui.label(heading("Your footage", 25., t.text));
            pill(ui, &format!("{} files", self.lib.media.len()), t.strong);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, t, "Open project", Some(Icon::Folder), Kind::Ghost).clicked() {
                    self.bus.pick(Picker::Open);
                }
                if button(ui, t, "Add script", Some(Icon::File), Kind::Secondary).clicked() {
                    self.bus.pick(Picker::Script);
                }
            });
        });
        ui.add_space(9.);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
            icon(ui.painter(), r.center(), 18., Icon::Search, t.dim);
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Search all transcripts")
                    .desired_width((ui.available_width() - 220.).clamp(160., 440.)),
            );
            if std::mem::take(&mut self.find_take) {
                search.request_focus();
                search.scroll_to_me(Some(Align::Center));
            }
            if search.changed() {
                self.matches.clear();
                if !self.query.trim().is_empty()
                    && let Some(brain) = &self.brain
                {
                    self.bus.search(brain.address.clone(), self.query.clone());
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(
                    ui,
                    t,
                    if self.clean {
                        "Show flagged"
                    } else {
                        "Hide flagged"
                    },
                    Some(Icon::Hide),
                    if self.clean {
                        Kind::Active
                    } else {
                        Kind::Ghost
                    },
                )
                .clicked()
                {
                    self.clean = !self.clean;
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5., 5.);
            if choice(ui, t, "All", self.filter.is_none()) {
                self.filter = None;
            }
            for bin in [
                Bin::TalkingHead,
                Bin::BRoll,
                Bin::ScreenRecording,
                Bin::Music,
                Bin::Graphic,
                Bin::Photo,
            ] {
                let n = self.lib.media.iter().filter(|m| m.bin == bin).count();
                if n > 0
                    && choice(
                        ui,
                        t,
                        &format!("{}  {n}", bin.label()),
                        self.filter == Some(bin),
                    )
                {
                    self.filter = Some(bin);
                }
            }
        });
        if let Some(gap) = self.lib.missing().next() {
            card(t, 12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    pill(ui, &format!("Line {} needs a shot", gap.number), t.warning);
                    ui.label(label(&gap.text, 13., t.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost(ui, t, "Choose in brief") {
                            self.step = 1;
                        }
                    });
                });
            });
        }
        ui.add_space(4.);
        let space = 12.;
        let columns = ((ui.available_width() + space) / 205.)
            .floor()
            .clamp(2., 5.) as usize;
        let w = (ui.available_width() - space * (columns - 1) as f32) / columns as f32;
        let list = self
            .lib
            .media
            .iter()
            .filter(|m| {
                (!self.clean || m.flags.is_empty())
                    && self.filter.is_none_or(|b| m.bin == b)
                    && (self.query.is_empty()
                        || self.matches.iter().any(|h| h.media_id == m.id)
                        || m.name().to_lowercase().contains(&self.query.to_lowercase()))
            })
            .collect::<Vec<_>>();
        if list.is_empty() {
            ui.label(label(
                "No matching clips. Try another phrase or clear a filter.",
                14.,
                t.dim,
            ));
        }
        for row in list.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space;
                for m in row {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, w * 0.51 + 54.), Sense::hover());
                    let top = Rect::from_min_size(r.min, vec2(w, w * 0.51));
                    let p = ui.painter();
                    p.rect_filled(r, 19, t.card);
                    if let Some(tex) = self.pictures.get(&m.id) {
                        image(ui, tex, top, 16);
                    } else {
                        p.rect_filled(top, 16, t.well);
                        icon(
                            p,
                            top.center(),
                            32.,
                            if m.bin == Bin::Music {
                                Icon::Sound
                            } else {
                                Icon::Photo
                            },
                            t.strong,
                        );
                    }
                    if m.probe.duration > 0. {
                        let badge = Rect::from_min_size(top.max - vec2(48., 26.), vec2(41., 19.));
                        p.rect_filled(badge, 12, Color32::from_black_alpha(176));
                        p.text(
                            badge.center(),
                            Align2::CENTER_CENTER,
                            duration(m.probe.duration),
                            bold(11.),
                            Color32::WHITE,
                        );
                    }
                    if !m.flags.is_empty() {
                        let b = top.min + vec2(18., 18.);
                        p.circle_filled(b, 11., t.ink);
                        icon(p, b, 16., Icon::Alert, rgb("FFBF7A"));
                    }
                    let clip = p.with_clip_rect(r.intersect(ui.clip_rect()).shrink(3.));
                    let origin = pos2(r.left() + 12., top.bottom() + 16.);
                    clip.text(origin, Align2::LEFT_CENTER, m.name(), bold(13.), t.text);
                    let detail = if let Some(h) = self.matches.iter().find(|h| h.media_id == m.id) {
                        format!("{}  {}", duration(h.at), h.text)
                    } else if !m.flags.is_empty() {
                        m.flags
                            .iter()
                            .map(|f| f.replace('_', " "))
                            .collect::<Vec<_>>()
                            .join(" · ")
                    } else {
                        m.bin.label().into()
                    };
                    clip.text(
                        origin + vec2(0., 20.),
                        Align2::LEFT_CENTER,
                        detail,
                        regular(11.5),
                        if m.flags.is_empty() { t.dim } else { t.warning },
                    );
                    resp.on_hover_text(format!(
                        "{}\n{}\n{}",
                        m.name(),
                        m.description,
                        m.transcript()
                    ));
                }
            });
        }
    }
    fn versions(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal(|ui| {
            ui.label(heading("Storyboards", 25., t.text));
            pill(ui, &format!("{} versions", self.plans.len()), t.strong);
        });
        ui.label(label(
            "Select a version to reorder its beats or change a caption.",
            13.,
            t.muted,
        ));
        ui.add_space(8.);
        for i in 0..self.plans.len() {
            let plan = &self.plans[i];
            let active = i == self.selected;
            let width = ui.available_width();
            let (r, response) = ui.allocate_exact_size(vec2(width, 78.), Sense::click());
            let p = ui.painter();
            p.rect(
                r,
                20,
                if active { t.selected } else { t.card },
                Stroke::new(1., if active { t.strong } else { t.edge }),
                StrokeKind::Inside,
            );
            let origin = r.min + vec2(16., 21.);
            p.text(
                origin,
                Align2::LEFT_CENTER,
                plan.id.to_uppercase(),
                bold(12.),
                t.strong,
            );
            p.text(
                origin + vec2(34., 0.),
                Align2::LEFT_CENTER,
                plan.strategy.title(),
                bold(15.),
                t.text,
            );
            let shots = if width > 720. { 3 } else { 2 };
            for (j, beat) in plan.beats.iter().take(shots).enumerate() {
                if let Some(clip) = beat.clips.iter().find(|c| c.picture())
                    && let Some(tex) = self.pictures.get(&clip.media_id)
                {
                    let at = r.right() - 16. - (shots - j) as f32 * 69.;
                    image(
                        ui,
                        tex,
                        Rect::from_min_size(pos2(at, r.top() + 18.), vec2(65., 42.)),
                        11,
                    );
                }
            }
            let right = r.right() - shots as f32 * 69. - 34.;
            p.text(
                pos2(right, origin.y),
                Align2::RIGHT_CENTER,
                duration(plan.duration()),
                regular(12.5),
                t.muted,
            );
            let galley = p.layout(
                plan.rationale.clone(),
                regular(12.),
                t.muted,
                right - origin.x,
            );
            p.galley(origin + vec2(0., 14.), galley, t.muted);
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.selected = i;
            }
        }
        ui.add_space(10.);
        if let Some(plan) = self.plans.get_mut(self.selected) {
            ui.label(heading(
                format!("{}  /  Beat order", plan.id.to_uppercase()),
                16.,
                t.text,
            ));
            let mut change = None;
            let mut edited = false;
            let mut at = 0.;
            let n = plan.beats.len();
            for (i, b) in plan.beats.iter_mut().enumerate() {
                card(t, 10).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if let Some(clip) = b.clips.iter().find(|c| c.picture())
                            && let Some(tex) = self.pictures.get(&clip.media_id)
                        {
                            let (r, _) = ui.allocate_exact_size(vec2(78., 44.), Sense::hover());
                            image(ui, tex, r, 13);
                        }
                        ui.vertical(|ui| {
                            ui.label(heading(
                                format!("{:?}   ·   {}", b.role, duration(at)),
                                12.,
                                t.strong,
                            ));
                            let width = (ui.available_width() - 210.).max(150.);
                            for cue in &mut b.cues {
                                edited |= ui
                                    .add(
                                        egui::TextEdit::singleline(&mut cue.text)
                                            .desired_width(width)
                                            .hint_text("Caption"),
                                    )
                                    .changed();
                            }
                            for g in &mut b.motion_graphics {
                                edited |= ui
                                    .add(
                                        egui::TextEdit::singleline(&mut g.text)
                                            .desired_width(width)
                                            .hint_text("On-screen title")
                                            .char_limit(100),
                                    )
                                    .changed();
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if i + 1 < n && ghost(ui, t, "Later") {
                                change = Some((i, i + 1));
                            }
                            if i > 0 && ghost(ui, t, "Earlier") {
                                change = Some((i, i - 1));
                            }
                        });
                    });
                });
                at += b.duration_s;
            }
            if let Some((from, to)) = change {
                plan.beats.swap(from, to);
                edited = true;
            }
            if edited {
                self.approved = false;
                self.report = None;
            }
        }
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
            ui.label(heading("Review cuts", 25., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.plans.len() > 1 && choice(ui, t, "Compare", compare) {
                    self.player.compare = !compare;
                }
                if self.pro && ghost(ui, t, "Open in Video") {
                    if self.available.contains(&1) {
                        self.editors.seek = Some(self.player.time);
                        self.persona = 1;
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Title(crate::title("Video")));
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
                    ui.painter().rect_filled(r, 18, Color32::BLACK);
                    if ready && let Some(tex) = &self.player.frames[slot] {
                        image(ui, tex, r, 18);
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
                format!("{} / {}", duration(self.player.time), duration(length)),
                12.,
                t.muted,
            ));
            ui.spacing_mut().slider_width = (ui.available_width() - 98.).max(100.);
            let mut time = self.player.time;
            if ui
                .add(egui::Slider::new(&mut time, 0.0..=length).show_value(false))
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
                .rect_filled(r, 10, if i % 2 == 0 { t.selected } else { t.well });
            ui.painter().with_clip_rect(r).text(
                r.center(),
                Align2::CENTER_CENTER,
                format!("{:?}", b.role),
                bold(12.),
                t.text,
            );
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
    fn export(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(heading(
            if self.report.is_some() {
                "Your exports are ready"
            } else {
                "Export your cuts"
            },
            25.,
            t.text,
        ));
        let finished = self.report.is_some();
        ui.label(label(
            if finished {
                "Open your masters, publishing copy or editable source files."
            } else {
                "Original media will be used for the finished movies."
            },
            14.,
            t.muted,
        ));
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!finished && self.busy.is_none(), |ui| {
                ui.checkbox(&mut self.brief.full_pack, "Full export pack");
            });
            let full = self
                .report
                .as_ref()
                .map_or(self.brief.full_pack, |r| r.pack.full);
            if full {
                for (name, aspect) in [("16:9", 16. / 9.), ("9:16", 9. / 16.), ("1:1", 1.)] {
                    let (r, _) = ui.allocate_exact_size(vec2(32., 28.), Sense::hover());
                    let height = if aspect > 1. { 16. } else { 24. };
                    ui.painter().rect_stroke(
                        Rect::from_center_size(r.center(), vec2(height * aspect, height)),
                        5,
                        Stroke::new(1.5, t.strong),
                        StrokeKind::Inside,
                    );
                    ui.label(heading(name, 13., t.text));
                }
                ui.label(label("Subject-aware framing", 12.5, t.muted));
            } else {
                ui.label(label("Main format only", 13., t.muted));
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
                    Some(Icon::Folder),
                    Kind::Secondary,
                )
                .clicked()
                && let Some(project) = &self.project
            {
                self.reveal(
                    project
                        .root
                        .join("renders/final/publish")
                        .join(&self.plans[self.selected].id),
                );
            }
        });
        if finished && self.covers.len() == 3 {
            let width = ((ui.available_width() - 18.) / 3.).min(320.);
            let mut chosen = None;
            ui.horizontal(|ui| {
                for (index, tex) in self.covers.iter().enumerate() {
                    let (r, click) =
                        ui.allocate_exact_size(vec2(width, width * 9. / 16.), Sense::click());
                    image(ui, tex, r, 18);
                    if click.hovered() {
                        ui.painter().rect_stroke(
                            r,
                            18,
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
        card(t, 18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for plan in &self.plans {
                let (w, h) = plan.target.aspect.dimensions(false);
                ui.horizontal(|ui| {
                    pill(ui, &plan.id.to_uppercase(), t.strong);
                    ui.label(heading(plan.strategy.title(), 14., t.text));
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
            ui.add_space(10.);
            ui.label(heading("Project location", 14., t.text));
            ui.label(label(p.root.display().to_string(), 13., t.dim));
            if button(ui, t, "Show project", Some(Icon::Folder), Kind::Secondary).clicked() {
                self.reveal(p.root.clone());
            }
        }
    }
}
fn rounded(r: Rect, rad: f32) -> Vec<egui::Pos2> {
    let mut points = vec![];
    let inner = r.shrink(rad);
    for (i, c) in [
        inner.right_top(),
        inner.right_bottom(),
        inner.left_bottom(),
        inner.left_top(),
    ]
    .into_iter()
    .enumerate()
    {
        for n in 0..=12 {
            let a = (i as f32 - 1. + n as f32 / 12.) * std::f32::consts::FRAC_PI_2;
            points.push(c + egui::Vec2::angled(a) * rad);
        }
    }
    points.push(points[0]);
    points
}
fn illustration(ui: &Ui, c: egui::Pos2, t: Palette) {
    let p = ui.painter();
    for i in -9..=9 {
        for j in -3..=3 {
            let alpha = (1. - i32::abs(i) as f32 / 10.) * 0.35;
            p.circle_filled(
                c + vec2(i as f32 * 17., j as f32 * 15.),
                1.1,
                t.dim.gamma_multiply(alpha),
            );
        }
    }
    for (center, angle, color, n) in [
        (c + vec2(-43., 5.), -0.22, rgb("BCA9FF"), 0),
        (c + vec2(42., 6.), 0.18, rgb("FAC07D"), 1),
        (c - vec2(0., 7.), -0.015, t.accent, 2),
    ] {
        let rot = egui::emath::Rot2::from_angle(angle);
        let points = rounded(Rect::from_center_size(center, vec2(78., 58.)), 14.)
            .into_iter()
            .map(|pt| center + rot * (pt - center))
            .collect();
        p.add(egui::Shape::convex_polygon(
            points,
            color,
            Stroke::new(3., t.panel),
        ));
        if n == 0 {
            let point = |x, y| center + rot * vec2(x, y);
            p.circle_filled(point(-18., -10.), 5.5, t.ink);
            p.add(egui::Shape::convex_polygon(
                vec![point(-31., 17.), point(-14., -1.), point(6., 17.)],
                t.ink,
                Stroke::NONE,
            ));
        } else if n == 1 {
            icon(p, center + vec2(12., 0.), 29., Icon::Sound, t.ink);
        } else {
            p.rect_stroke(
                Rect::from_center_size(center, vec2(61., 40.)),
                9,
                Stroke::new(1.6, t.ink),
                StrokeKind::Inside,
            );
            icon(p, center + vec2(2., 0.), 26., Icon::Play, t.ink);
        }
    }
    icon(p, c + vec2(61., -34.), 19., Icon::Agent, t.strong);
}
