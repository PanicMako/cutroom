//! Keep the version picker visible while editing a long list of scenes.
use crate::{app::Studio, studio::beat_name, workspace::Pending};
use egui::{
    Align, Align2, Layout, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};
use planner::EditPlan;
use render_farm::Report;
use std::collections::BTreeMap;
use ui_kit::*;

/// Keep the previous delivery usable again if every change is discarded.
/// Saving even one changed plan makes the previous renders out of date.
#[derive(Default)]
pub struct Changes {
    original: BTreeMap<usize, EditPlan>,
    approved: bool,
    report: Option<Report>,
}
impl Changes {
    pub fn record(
        &mut self,
        i: usize,
        before: &EditPlan,
        after: &EditPlan,
        approved: &mut bool,
        report: &mut Option<Report>,
    ) {
        if before == after {
            return;
        }
        if self.original.is_empty() {
            self.approved = std::mem::take(approved);
            self.report = report.take();
        }
        if self.original.entry(i).or_insert_with(|| before.clone()) == after {
            self.original.remove(&i);
            self.restore_if_clean(approved, report);
        }
    }
    fn restore_if_clean(&mut self, approved: &mut bool, report: &mut Option<Report>) {
        if self.original.is_empty() {
            *approved = std::mem::take(&mut self.approved);
            *report = self.report.take();
        }
    }
    pub fn changed(&self, index: usize) -> bool {
        self.original.contains_key(&index)
    }
    pub fn pending(&self) -> Option<Pending> {
        self.original
            .keys()
            .next()
            .copied()
            .map(Pending::Storyboard)
    }
    pub fn saved(&mut self, index: usize) {
        if self.original.remove(&index).is_some() {
            self.approved = false;
            self.report = None;
        }
    }
}
impl Studio {
    pub fn discard_board(&mut self, index: usize) {
        if let Some(original) = self.board_changes.original.remove(&index) {
            self.plans[index] = original;
            self.board_changes
                .restore_if_clean(&mut self.approved, &mut self.report);
        }
    }
    pub fn versions(&mut self, ui: &mut Ui) {
        let t = self.t;
        let count = self.plans.len();
        ui.horizontal(|ui| {
            ui.label(heading("Storyboards", 16., t.text));
            let versions = if count == 1 {
                "1 version".into()
            } else {
                format!("{count} versions")
            };
            pill(ui, &versions, t.strong);
        });
        ui.label(label(
            "Change the scene order, captions or titles. Approve to save and preview all versions.",
            13.,
            t.muted,
        ));
        ui.add_space(6.);
        if count == 0 {
            return;
        }
        let width = ui.available_width();
        if width < 820. {
            ui.horizontal_wrapped(|ui| {
                for (index, plan) in self.plans.iter().enumerate() {
                    if button(
                        ui,
                        t,
                        &plan.id.to_uppercase(),
                        None,
                        if index == self.selected {
                            Kind::On
                        } else {
                            Kind::Chip
                        },
                    )
                    .on_hover_text(plan.strategy.title())
                    .clicked()
                    {
                        self.selected = index;
                    }
                }
            });
            ScrollArea::vertical()
                .id_salt(("compact-scenes", self.selected))
                .show(ui, |ui| {
                    self.version_card(ui, self.selected);
                    ui.add_space(4.);
                    ui.add_enabled_ui(self.busy.is_none(), |ui| self.beat_order(ui));
                });
        } else {
            let left = (width * 0.42).clamp(360., 520.);
            ui.spacing_mut().item_spacing.x = 12.;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(left);
                    ScrollArea::vertical()
                        .id_salt("version-picker")
                        .show(ui, |ui| {
                            for index in 0..count {
                                self.version_card(ui, index);
                            }
                        });
                });
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.x = 8.;
                    ScrollArea::vertical()
                        .id_salt(("scenes", self.selected))
                        .show(ui, |ui| {
                            ui.add_enabled_ui(self.busy.is_none(), |ui| self.beat_order(ui))
                        });
                });
            });
        }
    }

    fn version_card(&mut self, ui: &mut Ui, index: usize) {
        let Some(plan) = self.plans.get(index) else {
            return;
        };
        let t = self.t;
        let active = index == self.selected;
        let id = plan.id.to_uppercase();
        let title = plan.strategy.title();
        let time = duration(plan.duration());
        let width = ui.available_width();
        let (r, response) = ui.allocate_exact_size(vec2(width, 83.), Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(
                Role::Button,
                ui.is_enabled(),
                active,
                format!("{id} {title}, {time}. {}", plan.rationale),
            )
        });
        let p = ui.painter();
        p.rect(
            r,
            4,
            if active {
                t.selected
            } else if response.hovered() {
                t.hover
            } else {
                t.panel
            },
            Stroke::new(
                if response.has_focus() { 2. } else { 1. },
                if active || response.has_focus() {
                    t.strong
                } else {
                    t.edge
                },
            ),
            StrokeKind::Inside,
        );
        if active {
            p.vline(r.left() + 1., r.y_range(), Stroke::new(2., t.accent));
        }
        let start = r.min + vec2(12., 18.);
        p.text(start, Align2::LEFT_CENTER, id, bold(12.), t.strong);
        p.text(
            start + vec2(32., 0.),
            Align2::LEFT_CENTER,
            title,
            bold(14.),
            t.text,
        );
        p.text(
            pos2(r.right() - 15., start.y),
            Align2::RIGHT_CENTER,
            time,
            regular(12.),
            t.muted,
        );
        let shots = if width >= 395. { 3 } else { 2 };
        let stride = if width >= 480. { 58. } else { 47. };
        let strip = r.right() - 11. - shots as f32 * stride;
        for (j, beat) in plan.beats.iter().take(shots).enumerate() {
            let thumb = Rect::from_min_size(
                pos2(strip + j as f32 * stride, r.top() + 39.),
                vec2(stride - 4., 31.),
            );
            if let Some(tex) = beat
                .clips
                .iter()
                .filter(|c| c.picture())
                .find_map(|c| self.pictures.get(&c.media_id))
            {
                image(ui, tex, thumb, 2);
            } else {
                p.rect_filled(thumb, 2, t.well);
                icon(p, thumb.center(), 16., Icon::Motion, t.strong);
            }
        }
        let mut job = egui::text::LayoutJob::simple(
            plan.rationale.clone(),
            regular(12.),
            t.muted,
            strip - start.x - 10.,
        );
        job.wrap.max_rows = 2;
        let summary = p.layout_job(job);
        let clipped = summary.elided;
        p.galley(
            pos2(start.x, r.top() + 54. - summary.size().y * 0.5),
            summary,
            t.muted,
        );
        let mut response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if clipped {
            response = response.on_hover_text(&plan.rationale);
        }
        if response.clicked() {
            self.selected = index;
        }
    }

    fn beat_order(&mut self, ui: &mut Ui) {
        let t = self.t;
        if self.workspace.has_draft(self.selected) {
            ui.horizontal_wrapped(|ui| {
                ui.label(label("This version has unapplied edits.", 13., t.warning));
                if action(ui, t, "Review changes") {
                    self.check_drafts(false);
                }
            });
            return;
        }
        if self.board_changes.original.contains_key(&self.selected) {
            ui.horizontal(|ui| {
                pill(ui, "Unsaved changes", t.warning);
                if choice(ui, t, "Reset version", false) {
                    self.discard_board(self.selected);
                }
            });
        }
        let Some(plan) = self.plans.get_mut(self.selected) else {
            return;
        };
        let before = plan.clone();
        let n = plan.beats.len();
        ui.horizontal(|ui| {
            ui.label(heading(
                format!("{}  /  Beat order", plan.id.to_uppercase()),
                16.,
                t.text,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(label(
                    if n == 1 {
                        "1 scene".into()
                    } else {
                        format!("{n} scenes")
                    },
                    12.,
                    t.muted,
                ));
            });
        });
        let mut change = None;
        let mut edited = false;
        let mut at = 0.;
        for (i, b) in plan.beats.iter_mut().enumerate() {
            egui::Frame::NONE
                .fill(t.panel)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (thumb, _) = ui.allocate_exact_size(vec2(64., 40.), Sense::hover());
                        if let Some(tex) = b
                            .clips
                            .iter()
                            .filter(|c| c.picture())
                            .find_map(|c| self.pictures.get(&c.media_id))
                        {
                            image(ui, tex, thumb, 2);
                        } else {
                            ui.painter().rect_filled(thumb, 2, t.well);
                            icon(ui.painter(), thumb.center(), 20., Icon::Motion, t.strong);
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.label(heading(beat_name(b.role), 13., t.text));
                            ui.label(label(
                                format!(
                                    "{}  –  {}",
                                    crate::workspace::timecode(at),
                                    crate::workspace::timecode(at + b.duration_s)
                                ),
                                12.,
                                t.muted,
                            ));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if i + 1 < n && choice(ui, t, "Later", false) {
                                change = Some((i, i + 1));
                            }
                            if i > 0 && choice(ui, t, "Earlier", false) {
                                change = Some((i, i - 1));
                            }
                        });
                    });
                    for cue in &mut b.cues {
                        edited |= field(ui, t, "Caption", &mut cue.text, 250);
                    }
                    for graphic in &mut b.motion_graphics {
                        edited |= field(ui, t, "Title", &mut graphic.text, 240);
                    }
                });
            at += b.duration_s;
        }
        if let Some((from, to)) = change {
            plan.beats.swap(from, to);
            edited = true;
        }
        if edited {
            self.board_changes.record(
                self.selected,
                &before,
                plan,
                &mut self.approved,
                &mut self.report,
            );
        }
    }
}
fn field(ui: &mut Ui, t: Palette, name: &str, value: &mut String, limit: usize) -> bool {
    ui.horizontal(|ui| {
        let caption = ui.add_sized(
            [65., 24.],
            egui::Label::new(label(
                name,
                12.,
                if value.trim().is_empty() {
                    t.warning
                } else {
                    t.muted
                },
            ))
            .halign(Align::Min),
        );
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(f32::INFINITY)
                .hint_text(format!("Enter a {} before approval", name.to_lowercase()))
                .char_limit(limit),
        )
        .labelled_by(caption.id)
        .changed()
    })
    .inner
}

#[test]
fn undoing_every_pending_change_restores_approval_unless_a_new_plan_was_saved() {
    let plan = |name: &str| EditPlan {
        id: "v1".into(),
        strategy: planner::Strategy::StoryArc,
        rationale: name.into(),
        target: planner::Target {
            aspect: planner::Aspect::Wide,
            duration_s: 10.,
            fps: 24.,
            loudness_lufs: -14.,
            style_card: None,
            style_strength: 0.,
            median_shot_s: None,
        },
        beats: vec![],
        flagged_lines: vec![],
        music: None,
        thumbnail_frames_s: vec![],
    };
    let (before, after) = (plan("first"), plan("second"));
    for save_first in [true, false] {
        let mut changes = Changes::default();
        let mut approved = true;
        let mut report = None;
        for index in [1, 0] {
            changes.record(index, &before, &after, &mut approved, &mut report);
            assert!(!approved);
        }
        assert_eq!(changes.pending(), Some(Pending::Storyboard(0)));
        if save_first {
            changes.saved(0);
        } else {
            changes.record(0, &after, &before, &mut approved, &mut report);
        }
        assert_eq!(changes.pending(), Some(Pending::Storyboard(1)));
        assert!(!approved);
        changes.record(1, &after, &before, &mut approved, &mut report);
        assert_eq!(changes.pending(), None);
        assert_ne!(approved, save_first);
    }
}
