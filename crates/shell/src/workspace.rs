//! Everyday edits stay in a single native surface. The same saved decisions
//! drive the review player, render queue, history and professional projects.
pub(crate) mod artwork;
pub(crate) mod covers;
mod drafts;
pub(crate) use drafts::Pending;
mod inspector;
mod rail;
mod timeline;

use crate::{
    app::{Busy, Dialog, Studio},
    review::Edit,
    studio::beat_name,
};
use craft_adapter::App;
use egui::{
    Align, Align2, Color32, Frame, Layout, Margin, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use planner::{EditPlan, GraphicKind, review::Direction};
use std::{collections::HashMap, path::PathBuf};
use ui_kit::*;

struct Draft {
    original: EditPlan,
    working: EditPlan,
    tab: usize,
}

#[derive(Default)]
pub struct Workspace {
    drafts: HashMap<usize, Draft>,
    video_tool: inspector::VideoTool,
    pub(crate) source: Option<usize>,
    wave: timeline::Waveform,
    pub artwork: artwork::Artwork,
    pub covers: covers::Covers,
    pub ruler: Option<Rect>,
}

impl Workspace {
    pub fn reset_plans(&mut self) {
        self.drafts.clear();
        self.wave = Default::default();
        self.covers = Default::default();
    }
    pub fn has_draft(&self, version: usize) -> bool {
        self.drafts
            .get(&version)
            .is_some_and(|d| d.original != d.working)
    }
    pub fn discard_changed(&mut self, plans: &[EditPlan]) {
        self.covers.discard_changed(plans);
        self.drafts
            .retain(|&i, d| plans.get(i) == Some(&d.original));
        self.wave = Default::default();
    }
    fn draft(&mut self, index: usize, plan: &EditPlan) -> Draft {
        self.drafts
            .remove(&index)
            .filter(|d| d.original == *plan)
            .unwrap_or_else(|| Draft {
                original: plan.clone(),
                working: plan.clone(),
                tab: 1,
            })
    }
}

pub(crate) const TITLES: [&str; 7] = [
    "Studio",
    "Video timeline",
    "Motion graphics",
    "Photo covers",
    "Sound mix",
    "Vector artwork",
    "Animation scenes",
];

impl Studio {
    pub fn uses_player(&self) -> bool {
        if self.persona == 0 {
            return self.step == 3;
        }
        matches!(self.persona, 1..=4) && !self.full_editor() && self.project.is_some()
    }

    pub fn quick_action(&mut self, tab: usize, action: usize) -> bool {
        if self.full_editor() || self.project.is_none() || self.busy.is_some() {
            return false;
        }
        if tab >= 5 {
            return self.artwork_action(tab, action);
        }
        let Some(plan) = self
            .plans
            .get(self.selected)
            .filter(|_| !self.revised_brief())
        else {
            if action == 0 {
                self.workspace.source = None;
                self.player.reset();
                return true;
            }
            return false;
        };
        match (tab, action) {
            (1 | 4, 0) => self.player.seek(0.),
            (2, 0 | 1) => {
                let mut graphics = plan.timeline().flat_map(|(at, beat)| {
                    beat.motion_graphics
                        .iter()
                        .map(move |g| (at + g.at_s, g.kind))
                });
                let found = if action == 1 {
                    graphics.find(|(_, kind)| *kind == GraphicKind::Title)
                } else {
                    graphics
                        .find(|(at, _)| *at > self.player.time + 0.05)
                        .or_else(|| {
                            plan.timeline().find_map(|(at, beat)| {
                                beat.motion_graphics.first().map(|g| (at + g.at_s, g.kind))
                            })
                        })
                };
                if let Some((at, _)) = found {
                    self.player.seek(at + 0.01);
                } else {
                    self.status = "Select a scene and choose Add title to make a graphic.".into();
                }
            }
            (3, 0) => {
                self.workspace.covers.show_saved = !self.workspace.covers.show_saved;
                self.player.playing = false;
            }
            (4, 2) => {
                let mut draft = self.workspace.draft(self.selected, plan);
                if let Some(music) = &mut draft.working.music {
                    music.duck_db = if music.duck_db < 0. { 0. } else { -12. };
                    draft.tab = 4;
                } else {
                    self.status =
                        "Choose a soundtrack in the mix before lowering it under speech.".into();
                }
                self.workspace.drafts.insert(self.selected, draft);
            }
            _ => return false,
        }
        true
    }

    pub fn workspace(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let compact = width < 810. || ui.available_height() < 580.;
        let gap = 4;
        let mode = self.persona;
        Frame::NONE.inner_margin(Margin::same(gap)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap as f32;
            if mode >= 5 {
                self.artboard(ui);
            } else if self.plans.is_empty() || self.revised_brief() {
                self.sources(ui);
            } else {
                self.cut(ui, compact);
            }
        });
    }

    fn sources(&mut self, ui: &mut Ui) {
        let t = self.t;
        let n = self.persona;
        let mut sources: Vec<_> = self
            .lib
            .media
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                planner::editable(m)
                    && if n == 4 {
                        m.probe.channels > 0
                    } else {
                        m.probe.video_codec.is_some()
                    }
            })
            .map(|(i, _)| i)
            .collect();
        sources.sort_by_key(|&i| {
            let m = &self.lib.media[i];
            (
                match n {
                    3 => m.bin != media_brain::Bin::Photo,
                    4 => m.bin != media_brain::Bin::Music,
                    _ => !planner::playable(m),
                },
                !m.flags.is_empty(),
            )
        });
        let id = self
            .workspace
            .source
            .filter(|i| sources.contains(i))
            .or_else(|| sources.first().copied());
        let h = ui.available_height();
        let width = ui.available_width();
        let pane = ui.available_rect_before_wrap();
        let right = (width * 0.31).clamp(226., 330.);
        let (viewer, list) = split(pane, right, 4.);
        panel(ui, t, viewer, "source-view", |ui| {
            ui.horizontal(|ui| {
                ui.label(heading(TITLES[n], 14., t.text));
                pill(ui, "Source", t.strong);
            });
            if let Some(id) = id {
                let m = &self.lib.media[id];
                let movie = m.probe.fps > 0. && m.probe.video_codec.is_some();
                let can_play = (movie || m.probe.channels > 0) && m.probe.duration > 0.;
                if self.workspace.source != Some(id) {
                    self.workspace.source = Some(id);
                    self.player.reset();
                    self.player.seek(0.);
                }
                let total = m.probe.duration.max(0.1);
                if can_play {
                    self.player.update(total);
                    self.player.time = self.player.time.min(total);
                    let path = m.source(true).to_owned();
                    if movie {
                        self.player.request(&self.bus, 0, 1000 + id, path, total);
                    } else {
                        self.player.listen(&self.bus, &path);
                    }
                    if self.player.playing {
                        ui.ctx().request_repaint();
                    }
                }
                let name = m.name().to_owned();
                let caption = m.transcript();
                let texture = if movie {
                    self.player.frames[0].as_ref()
                } else {
                    None
                }
                .or_else(|| self.pictures.get(&m.id));
                let room = (h - 190.).max(156.);
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), room), Sense::click());
                screen(
                    ui,
                    t,
                    r,
                    texture,
                    if n == 4 {
                        Icon::Sound
                    } else {
                        Icon::persona(n)
                    },
                );
                if can_play {
                    if response.clicked() {
                        self.player.playing = !self.player.playing;
                    }
                    self.transport(ui, total, true);
                }
                ui.add(egui::Label::new(heading(name, 14., t.text)).truncate());
                if !caption.is_empty() {
                    ui.add(egui::Label::new(label(caption, 13., t.muted)).truncate());
                }
            } else {
                ui.label(label("Add a clip to see it here. You can also create a new document in the full editor.", 14., t.muted));
                if action(ui, t, "Go to Studio") {
                    self.switch(0);
                    self.step = 0;
                }
            }
        });
        panel(ui, t, list, "source-list", |ui| {
            ui.horizontal(|ui| {
                ui.label(heading("Project media", 14., t.text));
                pill(ui, &sources.len().to_string(), t.strong);
            });
            let copy = if self.revised_brief() {
                "Your brief changed. Review it to update the cuts."
            } else {
                [
                    "",
                    "Plan a cut to trim shots, edit captions and reorder scenes.",
                    "Plan a cut to add titles and time them to your shots.",
                    "Approve a cut to design a cover from any frame.",
                    "Plan a cut to mix speech and music.",
                ][n]
            };
            ui.label(label(copy, 13., t.muted));
            if button(ui, t, "Continue to brief", Some(Icon::Arrow), Kind::Primary).clicked() {
                self.switch(0);
                self.step = 1;
            }
            line(ui, t);
            ScrollArea::vertical()
                .id_salt(("sources", n))
                .show(ui, |ui| {
                    for i in sources {
                        let m = &self.lib.media[i];
                        let (r, res) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 53.), Sense::click());
                        let on = id == Some(i);
                        if on || res.hovered() {
                            ui.painter()
                                .rect_filled(r, 3, if on { t.selected } else { t.hover });
                        }
                        let thumb = Rect::from_min_size(r.min + vec2(6., 7.), vec2(58., 39.));
                        if let Some(tex) = self.pictures.get(&m.id) {
                            image(ui, tex, thumb, 2);
                        } else {
                            icon(ui.painter(), thumb.center(), 21., Icon::Sound, t.strong);
                        }
                        let p = ui
                            .painter()
                            .with_clip_rect(r.shrink(4.).intersect(ui.clip_rect()));
                        p.text(
                            r.min + vec2(74., 17.),
                            Align2::LEFT_CENTER,
                            m.name(),
                            bold(12.5),
                            if on { t.strong } else { t.text },
                        );
                        p.text(
                            r.min + vec2(74., 36.),
                            Align2::LEFT_CENTER,
                            m.bin.label(),
                            regular(11.5),
                            t.dim,
                        );
                        if res
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.workspace.source = Some(i);
                            self.player.reset();
                            self.player.seek(0.);
                        }
                    }
                });
        });
    }

    fn cut(&mut self, ui: &mut Ui, compact: bool) {
        let t = self.t;
        let mode = self.persona;
        let gap = 4.;
        let mut root = ui.available_rect_before_wrap();
        let strip = if compact { 144. } else { 184. };
        let selected = self.selected;
        let ready = self.approved
            || (self.busy == Some(Busy::Render) && self.ready.contains(&self.plans[selected].id));
        let mut draft = self.workspace.draft(selected, &self.plans[selected]);
        let total = draft.working.duration();
        if !ready {
            self.player.playing = false;
        }
        self.player.update(total);
        self.player.time = self.player.time.clamp(0., (total - 0.001).max(0.));
        if self.player.playing {
            ui.ctx().request_repaint();
        }
        let active = draft.working.beat_at(self.player.time).unwrap_or_default();
        self.cut_rail(ui, &mut root, &draft, active);
        let top = Rect::from_min_max(root.min, root.max - vec2(0., strip + gap));
        let track = Rect::from_min_max(pos2(root.left(), top.bottom() + gap), root.max);
        let (viewer, inspector) = split(top, (top.width() * 0.32).clamp(239., 332.), gap);
        if ready {
            let path = self.preview_file(&draft.original);
            self.player
                .request(&self.bus, 0, selected, path.clone(), total);
            self.workspace.wave.load(ui.ctx(), path, total);
        }
        let mut change_cut = None;
        let mut revert = false;
        panel(ui, t, viewer, "cut-player", |ui| {
            ui.horizontal(|ui| {
                ui.label(heading(TITLES[mode], 14., t.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let title = format!(
                        "{}  ·  {}",
                        draft.original.id.to_uppercase(),
                        duration(total)
                    );
                    if button(ui, t, &title, Some(Icon::Down), Kind::Chip)
                        .on_hover_text("Choose a version")
                        .clicked()
                    {
                        self.dialog = Some(Dialog::Cuts);
                    }
                    if ui.available_width() > 142. {
                        ui.add(
                            egui::Label::new(label(draft.original.strategy.title(), 12., t.muted))
                                .truncate(),
                        );
                    }
                });
            });
            let room = ui.available_height() - 44.;
            let (r, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), room.max(96.)), Sense::click());
            let beat = &draft.working.beats[active];
            let start = draft.working.timeline().nth(active).unwrap().0;
            let local = self.player.time - start;
            let shot = beat
                .clips
                .iter()
                .find(|c| c.picture() && local >= c.offset_s && local < c.end())
                .and_then(|c| self.pictures.get(&c.media_id));
            let show_cover = mode == 3 && self.workspace.covers.show_saved;
            let saved = show_cover
                .then(|| self.cover_texture(self.editors.cover))
                .flatten();
            let frame = saved
                .or_else(|| {
                    if ready {
                        self.player.frames[0].as_ref()
                    } else {
                        None
                    }
                })
                .or(shot);
            screen(ui, t, r, frame, Icon::persona(mode));
            if !ready || draft.original != draft.working || saved.is_some() {
                let description = if saved.is_some() {
                    "Saved cover"
                } else if !ready {
                    "Storyboard"
                } else {
                    "Last preview"
                };
                badge(ui, r, description);
            }
            if response.clicked() && ready {
                self.workspace.covers.show_saved = false;
                self.player.playing = !self.player.playing;
            }
            self.transport(ui, total, ready);
        });
        panel(ui, t, inspector, ("inspector", mode), |ui| {
            if mode == 3 {
                self.cover_tools(ui, &draft.original, ready);
                return;
            }
            let tool = match mode {
                1 => "Shot",
                2 => "Graphic",
                _ => "Mixer",
            };
            ui.horizontal(|ui| {
                ui.label(heading(tool, 14., t.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glyph(ui, t, Icon::Clock, "Edit history") {
                        self.dialog = Some(Dialog::History);
                    }
                    let title = format!(
                        "{:02}  ·  {}",
                        active + 1,
                        beat_name(draft.working.beats[active].role)
                    );
                    pill(ui, &title, t.strong);
                });
            });
            line(ui, t);
            if mode == 1 {
                self.workspace.video_tool.tabs(ui, t);
            }
            let height = (ui.available_height() - 51.).max(65.);
            ScrollArea::vertical()
                .id_salt((
                    "properties",
                    mode,
                    active,
                    selected,
                    self.workspace.video_tool,
                ))
                .auto_shrink([false, false])
                .max_height(height)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = if compact { 4. } else { 8. };
                    ui.add_enabled_ui(self.busy.is_none(), |ui| {
                        let before = ui
                            .input(|i| !i.events.is_empty())
                            .then(|| draft.working.clone());
                        self.inspect_cut(ui, &mut draft.working, active);
                        if before.is_some_and(|plan| plan != draft.working) {
                            draft.tab = mode;
                        }
                    });
                });
            let changed = draft.original != draft.working;
            ui.horizontal(|ui| {
                if changed {
                    if ghost(ui, t, "Reset") {
                        revert = true;
                    }
                } else {
                    let can_undo = self
                        .review
                        .revisions
                        .get(selected)
                        .is_some_and(|r| !r.changes.is_empty());
                    ui.add_enabled_ui(self.busy.is_none() && can_undo && self.approved, |ui| {
                        if ghost(ui, t, "Undo") {
                            self.review_edit(Edit::Restore(Direction::Undo));
                        }
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let valid = draft.working.validate(&self.lib).is_ok();
                    let label = if self.approved {
                        "Apply changes"
                    } else {
                        "Storyboard"
                    };
                    let response = ui
                        .add_enabled_ui(
                            self.busy.is_none() && (changed || !self.approved) && valid,
                            |ui| button(ui, t, label, None, Kind::Primary),
                        )
                        .inner;
                    if !valid {
                        response.on_disabled_hover_text(
                            "Check the shot length, captions and title before applying.",
                        );
                    } else if response.clicked() {
                        if self.approved {
                            change_cut = Some(draft.working.clone());
                        } else {
                            self.board_changes.record(
                                selected,
                                &draft.original,
                                &draft.working,
                                &mut self.approved,
                                &mut self.report,
                            );
                            self.plans[selected] = draft.working.clone();
                            revert = true;
                            self.switch(0);
                            self.step = 2;
                        }
                    }
                });
            });
        });
        panel(ui, t, track, "strip", |ui| {
            self.tracks(ui, &draft.working, compact)
        });
        if let Some(plan) = change_cut {
            let mut required = vec![App::Video];
            if plan.beats.iter().any(|b| !b.motion_graphics.is_empty()) {
                required.push(App::Motion);
            }
            if self.require(&required) {
                self.review_edit(Edit::Manual(
                    Box::new(plan),
                    match mode {
                        1 => "Updated the shots and captions.",
                        2 => "Updated the motion graphics.",
                        _ => "Updated the soundtrack.",
                    },
                ));
            }
        }
        if !revert {
            self.workspace.drafts.insert(selected, draft);
        }
    }
    fn preview_file(&self, plan: &EditPlan) -> PathBuf {
        self.project
            .as_ref()
            .unwrap()
            .root
            .join(format!("renders/previews/{}.mp4", plan.id))
    }
    pub(crate) fn show_version(&mut self, n: usize) {
        if n == self.selected || n >= self.plans.len() || self.busy.is_some() {
            return;
        }
        if self.full_editor() {
            self.switch_document(self.persona, Some(n));
        } else {
            self.selected = n;
            self.player.reset();
            self.editors.graphic = 0;
            self.workspace.covers.show_saved = false;
        }
    }
    pub fn cuts_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        for (n, plan) in self.plans.iter().enumerate() {
            let title = format!(
                "{}    {}    ·    {}",
                plan.id.to_uppercase(),
                plan.strategy.title(),
                duration(plan.duration())
            );
            if choice(ui, t, &title, n == self.selected) {
                self.dialog = None;
                self.show_version(n);
                return;
            }
        }
    }
    fn transport(&mut self, ui: &mut Ui, total: f64, ready: bool) {
        let t = self.t;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let (text, glyph) = if self.player.playing {
                ("Pause", Icon::Pause)
            } else {
                ("Play", Icon::Play)
            };
            let width = ui.available_width();
            if ui
                .add_enabled_ui(ready, |ui| button(ui, t, text, Some(glyph), Kind::Ghost))
                .inner
                .on_hover_text("Play or pause · Space")
                .clicked()
            {
                self.workspace.covers.show_saved = false;
                self.player.playing = !self.player.playing;
            }
            ui.label(heading(timecode(self.player.time), 12., t.strong));
            if width >= 400. {
                ui.label(label(format!("/  {}", timecode(total)), 12., t.dim));
            }
            ui.spacing_mut().slider_width = (ui.available_width() - 79.).max(24.);
            let mut time = self.player.time;
            if ui
                .add(egui::Slider::new(&mut time, 0.0..=total).show_value(false))
                .accessible_name("Playhead in seconds")
                .changed()
            {
                self.workspace.covers.show_saved = false;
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
    }
}

pub(crate) fn timecode(time: f64) -> String {
    let hundredths = (time * 100.).round() as u64;
    format!(
        "{:02}:{:02}.{:02}",
        hundredths / 6000,
        hundredths / 100 % 60,
        hundredths % 100
    )
}
fn split(rect: Rect, right: f32, gap: f32) -> (Rect, Rect) {
    let x = rect.right() - right;
    (
        Rect::from_min_max(rect.min, pos2(x - gap, rect.bottom())),
        Rect::from_min_max(pos2(x, rect.top()), rect.max),
    )
}
fn panel(
    ui: &mut Ui,
    t: Palette,
    rect: Rect,
    id: impl std::hash::Hash + std::fmt::Debug,
    content: impl FnOnce(&mut Ui),
) {
    ui.painter().rect(
        rect,
        0,
        t.panel,
        Stroke::new(1., t.edge),
        StrokeKind::Inside,
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(rect.shrink(12.))
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.shrink(8.).intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = vec2(8., 4.);
    content(&mut child);
}
fn screen(ui: &Ui, t: Palette, rect: Rect, texture: Option<&egui::TextureHandle>, glyph: Icon) {
    let p = ui.painter();
    p.rect_filled(rect, 0, t.monitor);
    if let Some(tex) = texture {
        let aspect = tex.aspect_ratio();
        let w = rect.width().min(rect.height() * aspect);
        image(
            ui,
            tex,
            Rect::from_center_size(rect.center(), vec2(w, w / aspect)),
            0,
        );
    } else {
        icon(p, rect.center(), 44., glyph, t.strong);
    }
}
fn badge(ui: &Ui, rect: Rect, text: &str) {
    let r = Rect::from_min_size(rect.min + vec2(9., 9.), vec2(107., 25.));
    ui.painter()
        .rect_filled(r, 3, Color32::from_black_alpha(199));
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        bold(11.5),
        Color32::WHITE,
    );
}
