//! A virtualized source list and a persistent inspector share the selected
//! source with the player. Filtering never changes the underlying library.
use crate::{app::Studio, worker::Picker, workspace::timecode};
use egui::{
    Align, Align2, Frame, Layout, Margin, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use media_brain::{Bin, Media};
use ui_kit::*;

const BINS: [Bin; 6] = [
    Bin::TalkingHead,
    Bin::BRoll,
    Bin::ScreenRecording,
    Bin::Music,
    Bin::Graphic,
    Bin::Photo,
];

fn issue(m: &Media) -> String {
    m.flags
        .iter()
        .map(|flag| flag.replace('_', " "))
        .collect::<Vec<_>>()
        .join(" · ")
}
fn source_icon(bin: Bin) -> Icon {
    match bin {
        Bin::Music => Icon::Sound,
        Bin::Graphic | Bin::Photo => Icon::Photo,
        Bin::ScreenRecording => Icon::Monitor,
        _ => Icon::Video,
    }
}

fn subpane(ui: &mut Ui, rect: Rect, id: &str, t: Palette) -> Ui {
    ui.painter().rect_filled(rect, 0, t.panel);
    let mut pane = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect.shrink(8.))
            .layout(Layout::top_down(Align::Min)),
    );
    pane.set_clip_rect(rect.intersect(ui.clip_rect()));
    pane
}

impl Studio {
    pub(super) fn footage(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal(|ui| {
            ui.label(heading("Your footage", 16., t.text));
            pill(ui, &format!("{} files", self.lib.media.len()), t.accent);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, t, "Open project", Some(Icon::Folder), Kind::Ghost).clicked() {
                    self.bus.pick(Picker::Open);
                }
                if button(ui, t, "Add script", Some(Icon::FileText), Kind::Secondary).clicked() {
                    self.bus.pick(Picker::Script);
                }
            });
        });
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
            icon(ui.painter(), r.center(), 16., Icon::Search, t.dim);
            let search = ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Search clips or speech")
                        .desired_width((ui.available_width() - 198.).clamp(140., 480.)),
                )
                .accessible_name("Search clips or speech");
            if std::mem::take(&mut self.find_take) {
                search.request_focus();
            }
            let clear = !self.query.is_empty() && glyph(ui, t, Icon::Close, "Clear search");
            if clear {
                self.query.clear();
            }
            if search.changed() || clear {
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
        if let Some(gap) = self.lib.missing().next() {
            Frame::NONE
                .fill(t.panel)
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
                        icon(ui.painter(), r.center(), 16., Icon::Alert, t.warning);
                        ui.label(heading(
                            format!("Line {} needs a shot", gap.number),
                            12.,
                            t.warning,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ghost(ui, t, "Choose in brief") {
                                self.step = 1;
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(egui::Label::new(label(&gap.text, 12., t.muted)).truncate())
                                    .on_hover_text(&gap.text);
                            });
                        });
                    });
                });
        }
        let bins: Vec<_> = std::iter::once((None, "All", self.lib.media.len()))
            .chain(BINS.into_iter().filter_map(|b| {
                let n = self.lib.media.iter().filter(|m| m.bin == b).count();
                (n > 0).then_some((Some(b), b.label(), n))
            }))
            .collect();
        let wide = ui.available_width() >= 866.;
        if !wide {
            ui.horizontal_wrapped(|ui| {
                for &(bin, name, n) in &bins {
                    if choice(ui, t, &format!("{name}  {n}"), self.filter == bin) {
                        self.filter = bin;
                    }
                }
            });
        }
        ui.add_space(4.);
        let mut bounds = ui.available_rect_before_wrap();
        if wide {
            let rect = Rect::from_min_size(bounds.min, vec2(180., bounds.height()));
            bounds.min.x = rect.right() + 4.;
            let pane = &mut subpane(ui, rect, "media bins", t);
            pane.label(heading("Bins", 13., t.text));
            line(pane, t);
            for &(bin, title, n) in &bins {
                let active = self.filter == bin;
                let (r, resp) =
                    pane.allocate_exact_size(vec2(pane.available_width(), 28.), Sense::click());
                resp.widget_info(|| {
                    WidgetInfo::selected(Role::Button, true, active, format!("{title}  {n}"))
                });
                let p = pane.painter();
                if active || resp.hovered() {
                    p.rect_filled(r, 3, if active { t.selected } else { t.hover });
                }
                if resp.has_focus() {
                    p.rect_stroke(r, 3, Stroke::new(2., t.accent), StrokeKind::Inside);
                }
                let color = if active { t.accent } else { t.muted };
                let left = r.left_center();
                icon(
                    p,
                    left + vec2(13., 0.),
                    14.,
                    bin.map_or(Icon::Layers, source_icon),
                    color,
                );
                p.text(
                    left + vec2(26., 0.),
                    Align2::LEFT_CENTER,
                    title,
                    regular(12.),
                    color,
                );
                p.text(
                    r.right_center() - vec2(6., 0.),
                    Align2::RIGHT_CENTER,
                    n.to_string(),
                    regular(11.),
                    color,
                );
                if resp.clicked() {
                    self.filter = bin;
                }
            }
        }
        let needle = self.query.trim().to_lowercase();
        let hits: Vec<_> = self
            .lib
            .media
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                (!self.clean || m.flags.is_empty())
                    && self.filter.is_none_or(|b| b == m.bin)
                    && (needle.is_empty()
                        || m.name().to_lowercase().contains(&needle)
                        || self.matches.iter().any(|h| h.media_id == m.id))
            })
            .map(|(i, _)| i)
            .collect();
        let width = (bounds.width() * 0.35).clamp(220., 336.);
        let list = Rect::from_min_max(bounds.min, bounds.max - vec2(width + 4., 0.));
        let details = Rect::from_min_max(pos2(list.right() + 4., bounds.top()), bounds.max);
        let mut pick = self
            .workspace
            .source
            .filter(|i| hits.contains(i))
            .or_else(|| hits.first().copied());
        let pane = &mut subpane(ui, list, "media list", t);
        pane.horizontal(|ui| {
            ui.label(heading("Clips", 13., t.text));
            ui.label(label(format!("{} shown", hits.len()), 11., t.dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(label("Duration", 11., t.dim));
            });
        });
        line(pane, t);
        if hits.is_empty() {
            pane.label(label(
                "No matching clips. Clear a filter or try another phrase.",
                13.,
                t.muted,
            ));
            if ghost(pane, t, "Clear filters") {
                self.query.clear();
                self.filter = None;
                self.clean = false;
                self.matches.clear();
            }
        }
        pane.spacing_mut().item_spacing.y = 2.;
        ScrollArea::vertical()
            .id_salt(("clip rows", self.filter, self.clean, &needle))
            .show_rows(pane, 48., hits.len(), |ui, range| {
                for &index in &hits[range] {
                    let m = &self.lib.media[index];
                    let on = pick == Some(index);
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 48.), Sense::click());
                    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, m.name()));
                    let p = ui.painter();
                    if on || resp.hovered() {
                        p.rect_filled(r, 3, if on { t.selected } else { t.hover });
                    }
                    if on {
                        p.vline(r.left() + 1., r.y_range(), Stroke::new(2., t.accent));
                    }
                    if resp.has_focus() {
                        p.rect_stroke(r, 3, Stroke::new(2., t.accent), StrokeKind::Inside);
                    }
                    let thumb = Rect::from_min_size(r.min + vec2(8., 6.), vec2(64., 36.));
                    if let Some(tex) = self.pictures.get(&m.id) {
                        image(ui, tex, thumb, 2);
                    } else {
                        p.rect_filled(thumb, 2, t.monitor);
                        icon(
                            p,
                            thumb.center(),
                            18.,
                            source_icon(m.bin),
                            egui::Color32::LIGHT_GRAY,
                        );
                    }
                    let left = r.min + vec2(80., 15.);
                    let right = r.right_top() + vec2(-8., 15.);
                    let end = if m.probe.duration > 0. {
                        p.text(
                            right,
                            Align2::RIGHT_CENTER,
                            timecode(m.probe.duration),
                            egui::FontId::monospace(11.),
                            t.muted,
                        );
                        right.x - 68.
                    } else {
                        right.x
                    };
                    let title_clip =
                        Rect::from_min_max(pos2(left.x, r.top()), pos2(end, r.bottom()));
                    p.with_clip_rect(title_clip.intersect(ui.clip_rect())).text(
                        left,
                        Align2::LEFT_CENTER,
                        m.name(),
                        bold(12.),
                        t.text,
                    );
                    let flagged = !m.flags.is_empty();
                    let detail = if let Some(h) = self.matches.iter().find(|h| h.media_id == m.id) {
                        format!("{}   {}", timecode(h.at), h.text)
                    } else if flagged {
                        issue(m)
                    } else {
                        m.bin.label().into()
                    };
                    let clip = p.with_clip_rect(r.shrink(6.).intersect(ui.clip_rect()));
                    let mut sub = left + vec2(0., 18.);
                    if flagged {
                        icon(&clip, sub + vec2(7., 0.), 14., Icon::Alert, t.warning);
                        sub.x += 18.;
                    }
                    clip.text(
                        sub,
                        Align2::LEFT_CENTER,
                        detail,
                        regular(11.),
                        if flagged { t.warning } else { t.dim },
                    );
                    if resp.on_hover_text(m.name()).clicked() {
                        pick = Some(index);
                    }
                }
            });
        let pane = &mut subpane(ui, details, "source inspector", t);
        pane.label(heading("Selected clip", 13., t.text));
        line(pane, t);
        if let Some(i) = pick {
            if self.workspace.source != Some(i) {
                self.workspace.source = Some(i);
                self.player.reset();
            }
            ScrollArea::vertical()
                .id_salt(("source detail", i))
                .show(pane, |ui| self.source_details(ui, &self.lib.media[i]));
        } else {
            pane.label(label("Select a clip to view its details.", 13., t.muted));
        }
    }

    fn source_details(&self, ui: &mut Ui, m: &Media) {
        let t = self.t;
        let width = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(width, width * 9. / 16.), Sense::hover());
        ui.painter().rect_filled(r, 0, t.monitor);
        if let Some(tex) = self.pictures.get(&m.id) {
            let w = r.width().min(r.height() * tex.aspect_ratio());
            image(
                ui,
                tex,
                Rect::from_center_size(r.center(), vec2(w, w / tex.aspect_ratio())),
                0,
            );
        } else {
            icon(
                ui.painter(),
                r.center(),
                24.,
                source_icon(m.bin),
                egui::Color32::LIGHT_GRAY,
            );
        }
        ui.add_space(4.);
        ui.add(egui::Label::new(heading(m.name(), 13., t.text)).truncate())
            .on_hover_text(m.path.display().to_string());
        ui.label(label(m.bin.label(), 12., t.dim));
        let info = |ui: &mut Ui, key: &str, value: String| {
            ui.horizontal(|ui| {
                ui.label(label(key, 12., t.dim));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(value)
                            .monospace()
                            .size(12.)
                            .color(t.muted),
                    );
                });
            });
        };
        line(ui, t);
        let p = &m.probe;
        if p.width > 0 {
            info(ui, "Size", format!("{} × {}", p.width, p.height));
        }
        if p.duration > 0. {
            info(ui, "Duration", timecode(p.duration));
        }
        if p.fps > 0. {
            info(ui, "Frame rate", format!("{:.2} fps", p.fps));
        }
        if p.channels > 0 {
            info(ui, "Audio", format!("{} Hz · {} ch", p.rate, p.channels));
        }
        if !m.flags.is_empty() {
            ui.label(label(issue(m), 12., t.warning));
        }
        line(ui, t);
        if m.words.is_empty() {
            ui.label(heading("Description", 13., t.text));
            ui.label(label(&m.description, 12., t.muted));
        } else {
            ui.label(heading("Transcript", 13., t.text));
            ui.label(label(m.transcript(), 13., t.muted));
        }
    }
}
