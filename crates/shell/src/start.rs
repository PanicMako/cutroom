//! Project start and import share one stable layout.
use crate::{
    app::{Busy, Dialog, Studio},
    worker::{Import, Picker},
};
use egui::{
    Align, Align2, Frame, Layout, Margin, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use ui_kit::*;

fn sample(ui: &mut Ui, width: f32) {
    let id = egui::Id::unique("sample film");
    let tex = ui
        .ctx()
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let img = egui::ColorImage::from_rgba_premultiplied([960, 108], DEMO_STRIP);
            let tex = ui
                .ctx()
                .load_texture("Launch demo", img, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, tex.clone()));
            tex
        });
    let w = width.min(360.);
    let (area, _) = ui.allocate_exact_size(vec2(w, w * 0.1125), Sense::hover());
    let p = ui.painter();
    for i in 0..5 {
        let a = i as f32 / 5.;
        let b = a + 0.2;
        let dest =
            Rect::from_min_size(area.min + vec2(a * w, 0.), vec2(w / 5. - 2., area.height()));
        let uv = Rect::from_min_max(pos2(a, 0.), pos2(b, 1.));
        p.image(tex.id(), dest, uv, egui::Color32::WHITE);
    }
}

impl Studio {
    pub fn empty(&mut self, ui: &mut Ui) {
        let t = self.t;
        let bounds = ui.max_rect();
        let inset = if bounds.width() < 780. { 20. } else { 32. };
        let w = (bounds.width() - 2. * inset).clamp(320., 800.);
        let y = bounds.top() + ((bounds.height() - 540.) * 0.32).clamp(16., 72.);
        let x = bounds.center().x - w / 2.;
        let content = Rect::from_min_max(pos2(x, y), pos2(x + w, bounds.bottom() - 12.));
        let mut view = ui.new_child(
            UiBuilder::new()
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut view;
        ui.set_width(w);
        let busy = self.busy == Some(Busy::Index);
        ui.horizontal(|ui| {
            ui.label(heading("Start an edit", 20., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!busy, |ui| {
                        button(ui, t, "Open project", Some(Icon::Folder), Kind::Secondary)
                    })
                    .inner
                    .clicked()
                {
                    self.bus.pick(Picker::Open);
                }
            });
        });
        ui.add_space(8.);
        let compact = bounds.height() < 620.;
        let (area, _) =
            ui.allocate_exact_size(vec2(w, if compact { 172. } else { 208. }), Sense::hover());
        let c = area.center();
        let over = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let p = ui.painter().clone();
        p.rect(
            area,
            6,
            if over { t.selected } else { t.panel },
            if over {
                Stroke::new(2., t.accent)
            } else {
                Stroke::new(1., t.edge)
            },
            StrokeKind::Inside,
        );
        {
            // Overlay text and actions must not move the import page's cursor.
            let mut overlay = ui.new_child(UiBuilder::new().max_rect(area));
            let ui = &mut overlay;
            if busy {
                ui.put(
                    Rect::from_center_size(c - vec2(0., 46.), vec2(22., 22.)),
                    egui::Spinner::new().color(t.accent),
                );
                painted_label(
                    ui,
                    c - vec2(0., 15.),
                    Align2::CENTER_CENTER,
                    "Indexing footage",
                    bold(16.),
                    t.text,
                );
                painted_label(
                    ui,
                    c + vec2(0., 10.),
                    Align2::CENTER_CENTER,
                    &self.progress.0,
                    regular(13.),
                    t.muted,
                );
                let bar = Rect::from_center_size(c + vec2(0., 40.), vec2(w.min(384.) - 32., 4.));
                p.rect_filled(bar, 2, t.edge);
                p.rect_filled(
                    Rect::from_min_size(
                        bar.min,
                        vec2(bar.width() * self.progress.1.clamp(0., 1.), 4.),
                    ),
                    2,
                    t.accent,
                );
            } else {
                icon(
                    &p,
                    c - vec2(0., 52.),
                    24.,
                    Icon::Upload,
                    if over { t.accent } else { t.muted },
                );
                painted_label(
                    ui,
                    c - vec2(0., 18.),
                    Align2::CENTER_CENTER,
                    if over {
                        "Release to add footage"
                    } else {
                        "Drop your footage here"
                    },
                    bold(16.),
                    t.text,
                );
                painted_label(
                    ui,
                    c + vec2(0., 6.),
                    Align2::CENTER_CENTER,
                    "Video, audio, photos and an optional script",
                    regular(13.),
                    t.dim,
                );
                let mut actions = ui.new_child(
                    UiBuilder::new()
                        .max_rect(Rect::from_center_size(c + vec2(0., 48.), vec2(253., 32.)))
                        .layout(Layout::left_to_right(Align::Center)),
                );
                if button(
                    &mut actions,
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
                    &mut actions,
                    t,
                    "Choose folder",
                    Some(Icon::Folder),
                    Kind::Secondary,
                )
                .clicked()
                {
                    self.bus.pick(Picker::Folder);
                }
            }
        }
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal(|ui| {
                let folder = &self.preferences.destination;
                let name = folder
                    .path()
                    .and_then(|p| p.file_name())
                    .and_then(|s| s.to_str());
                let title = name
                    .map(|name| format!("Save to · {name}"))
                    .filter(|s| {
                        !s.contains(['\n', '\r'])
                            && ui
                                .painter()
                                .layout_no_wrap(s.clone(), regular(12.), t.text)
                                .size()
                                .x
                                <= 198.
                    })
                    .unwrap_or_else(|| "Save location".into());
                if named_button(
                    ui,
                    t,
                    &title,
                    Some(Icon::Folder),
                    Kind::Ghost,
                    "Save location",
                )
                .on_hover_text(folder.display())
                .clicked()
                {
                    self.dialog = Some(Dialog::Projects);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let speech = crate::appearance::speech_name(self.preferences.speech);
                    if button(
                        ui,
                        t,
                        &format!("Speech · {speech}"),
                        Some(Icon::Down),
                        Kind::Ghost,
                    )
                    .on_hover_text("Choose a language or use local subtitles")
                    .clicked()
                    {
                        self.dialog = Some(Dialog::Speech);
                    }
                });
            });
        });
        if busy {
            return;
        }
        ui.add_space(if compact { 8. } else { 20. });
        ui.horizontal(|ui| {
            ui.label(heading("Try a sample project", 14., t.text));
            ui.label(label("Product launch", 12., t.dim));
        });
        Frame::NONE
            .fill(t.panel)
            .corner_radius(4)
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(w - 24.);
                ui.horizontal(|ui| {
                    sample(ui, (w - 330.).max(136.));
                    ui.add_space(4.);
                    ui.vertical(|ui| {
                        ui.label(heading("Daylight", 13., t.text));
                        ui.label(label("11 clips, music and a script", 12., t.muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, t, "Try demo", Some(Icon::Play), Kind::Secondary).clicked() {
                            self.import(vec![project::demo()]);
                        }
                    });
                });
            });
        ui.add_space(if compact { 8. } else { 16. });
        ui.horizontal(|ui| {
            ui.label(heading("Recent projects", 14., t.text));
            if !self.preferences.recent().is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ghost(ui, t, "View all") {
                        self.dialog = Some(Dialog::Projects);
                    }
                });
            }
        });
        line(ui, t);
        if self.preferences.recent().is_empty() {
            ui.label(label(
                "Projects you open on this device will appear here.",
                12.,
                t.dim,
            ));
        } else {
            let mut reopen = None;
            ScrollArea::vertical()
                .id_salt("start recent projects")
                .show(ui, |ui| {
                    for path in self.preferences.recent() {
                        let title = path.file_stem().unwrap_or_default().to_string_lossy();
                        let (row, response) = ui.allocate_exact_size(vec2(w, 32.), Sense::click());
                        response.widget_info(|| {
                            WidgetInfo::labeled(Role::Button, true, format!("Reopen {title}"))
                        });
                        if response.hovered() || response.has_focus() {
                            ui.painter().rect_filled(row, 3, t.hover);
                        }
                        icon(
                            ui.painter(),
                            row.left_center() + vec2(12., 0.),
                            16.,
                            Icon::File,
                            t.dim,
                        );
                        ui.painter()
                            .with_clip_rect(row.intersect(ui.clip_rect()).shrink2(vec2(26., 0.)))
                            .text(
                                row.left_center() + vec2(28., 0.),
                                Align2::LEFT_CENTER,
                                title.as_ref(),
                                regular(13.),
                                t.text,
                            );
                        icon(
                            ui.painter(),
                            row.right_center() - vec2(12., 0.),
                            14.,
                            Icon::Right,
                            t.muted,
                        );
                        if response.on_hover_text(path.display().to_string()).clicked() {
                            reopen = Some(path.clone());
                        }
                    }
                });
            if let Some(path) = reopen {
                self.request_import(Import::Saved(path));
            }
        }
    }
}
