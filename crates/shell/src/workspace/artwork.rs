use super::*;
use crate::worker::{Message, Picker};
use render_farm::artwork::{Design, Element, SIZE};

#[derive(Default)]
struct Sheet {
    model: Design,
    original: Design,
    selection: usize,
    saved: Option<PathBuf>,
    play: bool,
    time: f32,
    undo: Vec<Design>,
    dragging: Option<Design>,
}
pub struct Artwork {
    sheets: [Sheet; 2],
}
impl Default for Artwork {
    fn default() -> Self {
        Self {
            sheets: [
                Sheet::default(),
                Sheet {
                    model: Design::scene(),
                    original: Design::scene(),
                    ..Default::default()
                },
            ],
        }
    }
}
impl Artwork {
    pub fn load(p: &project::Project) -> Self {
        let mut state = Self::default();
        for (i, app) in [App::Vector, App::Animation].into_iter().enumerate() {
            if let Some((design, file)) = Design::latest(p, app) {
                state.sheets[i].original = design.clone();
                state.sheets[i].model = design;
                state.sheets[i].saved = Some(file);
            }
        }
        state
    }
    pub fn document(&self, app: App) -> Option<PathBuf> {
        self.sheets[match app {
            App::Vector => 0,
            App::Animation => 1,
            _ => return None,
        }]
        .saved
        .clone()
    }
    pub fn saved(&mut self, app: App, document: PathBuf) {
        let sheet = &mut self.sheets[usize::from(app == App::Animation)];
        sheet.original = sheet.model.clone();
        sheet.saved = Some(document);
    }
    pub(super) fn changed(&self, tab: usize) -> bool {
        let sheet = &self.sheets[tab - 5];
        sheet.original != sheet.model
    }
    pub(super) fn reset(&mut self, tab: usize) {
        let sheet = &mut self.sheets[tab - 5];
        sheet.model = sheet.original.clone();
        sheet.undo.clear();
        sheet.selection = 0;
        sheet.dragging = None;
        sheet.play = false;
    }
}

fn ease(smooth: bool, t: f32) -> f32 {
    if !smooth {
        t
    } else if t < 0.5 {
        2. * t * t
    } else {
        1. - 2. * (1. - t).powi(2)
    }
}
fn bounds(layer: &Element, origin: egui::Pos2, scale: f32, offset: egui::Vec2) -> Rect {
    Rect::from_center_size(
        origin + (egui::Vec2::from(layer.center) + offset) * scale,
        egui::Vec2::from(layer.size) * scale,
    )
}

impl Sheet {
    fn board(&mut self, ui: &mut Ui, t: Palette, animated: bool) {
        let h = ui.available_height() - if animated { 52. } else { 49. };
        let (outer, res) = ui.allocate_exact_size(
            vec2(ui.available_width(), h.max(112.)),
            Sense::click_and_drag(),
        );
        let p = ui.painter();
        p.rect_filled(outer, 0, t.monitor);
        let scale = ((outer.width() - 28.) / SIZE[0] as f32)
            .min((outer.height() - 28.) / SIZE[1] as f32)
            .max(0.05);
        let sheet =
            Rect::from_center_size(outer.center(), vec2(SIZE[0] as f32, SIZE[1] as f32) * scale);
        p.rect_filled(sheet, 3, Color32::WHITE);
        if self.play && animated {
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            self.time = (self.time + dt * 24. / (self.model.frames - 1) as f32).min(1.);
            if self.time >= 1. {
                self.play = false;
            }
            ui.ctx().request_repaint();
        }
        let mut offset = egui::Vec2::from(self.model.delta) * ease(self.model.smooth, self.time);
        if (res.clicked() || res.drag_started())
            && let Some(pt) = res.interact_pointer_pos()
        {
            self.play = false;
            if animated {
                self.time = if self.time < 0.5 { 0. } else { 1. };
            } else if let Some(which) = self
                .model
                .layers
                .iter()
                .rposition(|l| bounds(l, sheet.min, scale, offset).contains(pt))
            {
                self.selection = which;
            }
        }
        if res.dragged() {
            let delta = res.drag_delta() / scale;
            if animated {
                if self.time < 0.5 {
                    let mut movement = delta;
                    for l in &self.model.layers {
                        let pos = egui::Vec2::from(l.center);
                        movement = movement.clamp(-pos, vec2(1280., 720.) - pos);
                    }
                    for l in &mut self.model.layers {
                        l.center = (egui::Vec2::from(l.center) + movement).into();
                    }
                    self.model.delta = (egui::Vec2::from(self.model.delta) - movement).into();
                } else {
                    let mut movement = egui::Vec2::from(self.model.delta) + delta;
                    for l in &self.model.layers {
                        let pos = egui::Vec2::from(l.center);
                        movement = movement.clamp(-pos, vec2(1280., 720.) - pos);
                    }
                    self.model.delta = movement.into();
                }
                offset = egui::Vec2::from(self.model.delta) * self.time;
            } else {
                let center = &mut self.model.layers[self.selection].center;
                *center = (egui::Vec2::from(*center) + delta)
                    .clamp(egui::Vec2::ZERO, vec2(1280., 720.))
                    .into();
            }
        }
        let clipped = p.with_clip_rect(sheet.intersect(ui.clip_rect()));
        if animated && !self.play {
            let start = sheet.min + egui::Vec2::from(self.model.layers[0].center) * scale;
            let end = start + egui::Vec2::from(self.model.delta) * scale;
            let stroke = Stroke::new(1.6, rgb("5B75B8"));
            for i in 0..26 {
                let point = start.lerp(end, i as f32 / 25.);
                clipped.circle_filled(point, 1.6, stroke.color);
            }
            for (i, pos) in [start, end].into_iter().enumerate() {
                clipped.circle(pos, 10., Color32::WHITE, stroke);
                clipped.text(
                    pos,
                    Align2::CENTER_CENTER,
                    if i == 0 { "1" } else { "2" },
                    bold(11.),
                    rgb("263C69"),
                );
            }
        }
        for layer in &self.model.layers {
            let [r, g, b] = layer.color;
            let color = Color32::from_rgb(r, g, b);
            let rect = bounds(layer, sheet.min, scale, offset);
            if layer.oval {
                clipped.add(egui::epaint::EllipseShape::filled(
                    rect.center(),
                    rect.size() / 2.,
                    color,
                ));
            } else {
                clipped.rect_filled(rect, (layer.radius * scale).min(255.) as u8, color);
            }
        }
        if !animated {
            let rect =
                bounds(&self.model.layers[self.selection], sheet.min, scale, offset).expand(4.);
            let blue = rgb("3C6CDC");
            clipped.rect_stroke(rect, 2, Stroke::new(1.5, blue), StrokeKind::Middle);
            for point in [
                rect.left_top(),
                rect.right_top(),
                rect.left_bottom(),
                rect.right_bottom(),
            ] {
                clipped.circle(point, 3.2, Color32::WHITE, Stroke::new(1.5, blue));
            }
        }
        res.on_hover_cursor(egui::CursorIcon::Grab);
        if animated {
            ui.horizontal(|ui| {
                let label = if self.play { "Pause" } else { "Play" };
                if button(
                    ui,
                    t,
                    label,
                    Some(if self.play { Icon::Pause } else { Icon::Play }),
                    Kind::Ghost,
                )
                .clicked()
                {
                    if self.time >= 1. {
                        self.time = 0.;
                    }
                    self.play = !self.play;
                }
                ui.spacing_mut().slider_width = (ui.available_width() - 84.).max(40.);
                if ui
                    .add(egui::Slider::new(&mut self.time, 0. ..=1.).show_value(false))
                    .accessible_name("Animation progress")
                    .changed()
                {
                    self.play = false;
                }
                let seconds = self.time as f64 * (self.model.frames - 1) as f64 / 24.;
                ui.label(heading(timecode(seconds), 12., t.strong));
            });
        } else {
            ScrollArea::horizontal().id_salt("layers").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(label("Layers", 12., t.muted));
                    for (i, item) in self.model.layers.iter().enumerate() {
                        let name = if item.oval { "Oval" } else { "Box" };
                        if choice(ui, t, &format!("{}  {name}", i + 1), self.selection == i) {
                            self.selection = i;
                        }
                    }
                });
            });
        }
    }
    fn properties(&mut self, ui: &mut Ui, t: Palette, animated: bool) {
        if animated {
            ui.label(heading("Keyframe", 14., t.text));
            ui.horizontal(|ui| {
                for (n, title) in ["Start", "End"].into_iter().enumerate() {
                    if choice(ui, t, title, self.time == n as f32 && !self.play) {
                        self.time = n as f32;
                        self.play = false;
                    }
                }
            });
            ui.label(label(
                "Choose a keyframe, then drag the artwork to set its position.",
                12.5,
                t.muted,
            ));
            let mut seconds = self.model.frames as f64 / 24.;
            super::inspector::slider(ui, t, "Length", &mut seconds, 0.5..=5., " s");
            self.model.frames = (seconds * 24.).round() as u32;
            ui.label(heading("Timing", 13., t.text));
            ui.horizontal(|ui| {
                for (smooth, label) in [(true, "Ease in & out"), (false, "Linear")] {
                    if choice(ui, t, label, self.model.smooth) {
                        self.model.smooth = smooth;
                    }
                }
            });
            ui.label(label(
                format!("{} frames  ·  24 fps", self.model.frames),
                12.,
                t.dim,
            ));
            line(ui, t);
            ui.label(label(
                "Save a scene to get its editable project, a poster and a movie.",
                12.,
                t.muted,
            ));
        } else {
            ui.label(heading("Add a layer", 13., t.text));
            ui.add_enabled_ui(self.model.layers.len() < 64, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (oval, name) in [(true, "Oval"), (false, "Box")] {
                        if button(ui, t, name, Some(Icon::Plus), Kind::Chip).clicked() {
                            self.model.layers.push(Element {
                                oval,
                                center: [640., 360.],
                                size: [144., 144.],
                                color: [108, 207, 174],
                                radius: 18.,
                            });
                            self.selection = self.model.layers.len() - 1;
                        }
                    }
                })
            });
            line(ui, t);
            let l = &mut self.model.layers[self.selection];
            ui.horizontal(|ui| {
                ui.label(heading("Fill", 13., t.text));
                ui.color_edit_button_srgb(&mut l.color);
                for color in [
                    [141, 177, 251],
                    [251, 157, 111],
                    [167, 143, 245],
                    [34, 48, 83],
                ] {
                    let (r, res) = ui.allocate_exact_size(vec2(20., 22.), Sense::click());
                    ui.painter().circle_filled(
                        r.center(),
                        9.,
                        Color32::from_rgb(color[0], color[1], color[2]),
                    );
                    if res
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        l.color = color;
                    }
                }
            });
            for (v, title) in l.size.iter_mut().zip(["Width", "Height"]) {
                let mut value = *v as f64;
                super::inspector::slider(ui, t, title, &mut value, 12. ..=720., " px");
                *v = value as f32;
            }
            if !l.oval {
                let mut radius = l.radius as f64;
                super::inspector::slider(ui, t, "Corners", &mut radius, 0. ..=360., " px");
                l.radius = radius as f32;
            }
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(self.model.layers.len() > 1, |ui| {
                    if choice(ui, t, "Remove", false) {
                        self.model.layers.remove(self.selection);
                        self.selection = self.selection.min(self.model.layers.len() - 1);
                    }
                });
                if choice(ui, t, "To front", false) {
                    let l = self.model.layers.remove(self.selection);
                    self.model.layers.push(l);
                    self.selection = self.model.layers.len() - 1;
                }
            });
        }
    }
    fn history(&mut self, ui: &Ui, before: Design) {
        if self.model != before && self.dragging.is_none() {
            self.dragging = Some(before);
        }
        if !ui.input(|i| i.pointer.primary_down())
            && let Some(prior) = self.dragging.take()
            && prior != self.model
        {
            if self.undo.len() == 40 {
                self.undo.remove(0);
            }
            self.undo.push(prior);
        }
    }
}

impl Studio {
    pub(super) fn artwork_action(&mut self, tab: usize, which: usize) -> bool {
        let app = if tab == 5 {
            App::Vector
        } else {
            App::Animation
        };
        if which == 0 {
            if let Some(path) = self.workspace.artwork.document(app) {
                self.reveal(path.parent().unwrap().to_owned());
            } else {
                self.status = "Save a first version here to open its project folder.".into();
            }
        } else if tab == 5 && self.workspace.artwork.changed(5) {
            self.status = "Save your artwork to use the latest changes in the brand kit.".into();
        } else if tab == 5 {
            if let Some(path) = self.workspace.artwork.document(app) {
                self.pick(Picker::Logo, vec![path.with_file_name("Artwork.png")]);
            } else {
                self.status =
                    "Save artwork first, then choose Logo to use it in your brand kit.".into();
            }
        } else {
            let sheet = &mut self.workspace.artwork.sheets[1];
            sheet.play = false;
            sheet.time = if sheet.time < 0.5 { 1. } else { 0. };
        }
        true
    }
    pub(super) fn artboard(&mut self, ui: &mut Ui) {
        let t = self.t;
        let n = self.persona;
        let animated = n == 6;
        let app = if animated {
            App::Animation
        } else {
            App::Vector
        };
        let mut rect = ui.available_rect_before_wrap();
        let mut rail = rail::Rail::new(ui, t, &mut rect);
        let (canvas, inspector) = split(rect, (rect.width() * 0.30).clamp(236., 324.), 4.);
        let sheet = &mut self.workspace.artwork.sheets[usize::from(animated)];
        let mut save = false;
        let mut undo = false;
        let before = sheet.model.clone();
        let wait = self
            .busy
            .is_some()
            .then_some("Finish the current task first.");
        if animated {
            for (n, glyph, title) in [
                (0., Icon::Left, "Go to start keyframe"),
                (1., Icon::Right, "Go to end keyframe"),
            ] {
                if rail.tool(glyph, title, Some(sheet.time == n && !sheet.play), wait) {
                    sheet.time = n;
                    sheet.play = false;
                }
            }
            if rail.tool(
                if sheet.play { Icon::Pause } else { Icon::Play },
                "Play or pause scene",
                Some(sheet.play),
                wait,
            ) {
                if sheet.time >= 1. {
                    sheet.time = 0.;
                }
                sheet.play = !sheet.play;
            }
        } else {
            if rail.tool(
                Icon::Layers,
                "Bring layer to front",
                None,
                wait.or((sheet.selection + 1 == sheet.model.layers.len())
                    .then_some("This is the front layer.")),
            ) {
                let layer = sheet.model.layers.remove(sheet.selection);
                sheet.model.layers.push(layer);
                sheet.selection = sheet.model.layers.len() - 1;
            }
            if rail.tool(
                Icon::Plus,
                "Duplicate layer",
                None,
                wait.or((sheet.model.layers.len() >= 64).then_some("Remove a layer first.")),
            ) {
                let mut copy = sheet.model.layers[sheet.selection].clone();
                copy.center[0] = (copy.center[0] + 24.).min(1280.);
                copy.center[1] = (copy.center[1] + 24.).min(720.);
                sheet.model.layers.push(copy);
                sheet.selection = sheet.model.layers.len() - 1;
            }
            if rail.tool(
                Icon::Trash,
                "Remove selected layer",
                None,
                wait.or((sheet.model.layers.len() == 1).then_some("Keep at least one layer.")),
            ) {
                sheet.model.layers.remove(sheet.selection);
                sheet.selection = sheet.selection.min(sheet.model.layers.len() - 1);
            }
        }
        rail.group();
        undo |= rail.tool(
            Icon::Undo,
            "Undo last change",
            None,
            wait.or(sheet.undo.is_empty().then_some("No earlier change.")),
        );
        let mut load_logo = false;
        let mut reveal = None;
        panel(ui, t, canvas, "drawing", |ui| {
            ui.horizontal(|ui| {
                ui.label(heading(TITLES[n], 14., t.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    pill(ui, "1280 × 720", t.strong);
                });
            });
            ui.add_enabled_ui(self.busy.is_none(), |ui| sheet.board(ui, t, animated));
        });
        panel(ui, t, inspector, ("shape", n), |ui| {
            ui.horizontal(|ui| {
                ui.label(heading(
                    if animated { "Movement" } else { "Shape" },
                    14.,
                    t.text,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(!sheet.undo.is_empty() && self.busy.is_none(), |ui| {
                        undo |= ghost(ui, t, "Undo");
                    });
                });
            });
            line(ui, t);
            let height = (ui.available_height() - 50.).max(70.);
            ScrollArea::vertical().id_salt(21).max_height(height).auto_shrink([false,false]).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_enabled_ui(self.busy.is_none(),|ui|sheet.properties(ui,t,animated));
                if animated && self.available.contains(&5) && self.busy.is_none() && choice(ui,t,"Use Vector layers",false){load_logo=true;}
                if !animated {
                    ui.label(label("Drag shapes on the canvas. Save to create SVG and PNG files alongside the editable artwork.",12.5,t.muted));
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(self.busy.is_none(), |ui| {
                    save = button(
                        ui,
                        t,
                        if animated {
                            "Save scene"
                        } else {
                            "Save artwork"
                        },
                        Some(Icon::Export),
                        Kind::Primary,
                    )
                    .clicked();
                });
                if let Some(file) = &sheet.saved
                    && glyph(ui, t, Icon::Folder, "Show saved files")
                {
                    let folder = file.parent().unwrap().to_owned();
                    reveal = Some(folder);
                }
            });
        });
        sheet.history(ui, before);
        if undo && let Some(prior) = sheet.undo.pop() {
            sheet.model = prior;
            sheet.selection = sheet.selection.min(sheet.model.layers.len() - 1);
        }
        if save && let Some(project) = self.project.clone() {
            let design = sheet.model.clone();
            self.start(
                Busy::Export,
                if animated {
                    "Rendering the scene"
                } else {
                    "Saving the artwork"
                },
            );
            let queue = self.queue.clone();
            self.bus.do_work("The drawing could not be saved. Check storage space and the installed editor, then try again.",move |bus|{
                let document=design.save(&project,app,&queue)?;
                bus.send(Message::Documents(module_manager::required(&project.root)));
                bus.send(Message::ArtworkSaved(app,document));
                Ok(())
            });
        }
        if load_logo {
            let [logo, scene] = &mut self.workspace.artwork.sheets;
            scene.undo.push(scene.model.clone());
            scene.model.layers = logo.model.layers.clone();
            scene.model.delta = [0., 0.];
            scene.selection = 0;
            scene.time = 1.;
            scene.play = false;
            self.status = "Drag the artwork to set its ending position.".into();
        }
        if let Some(folder) = reveal {
            self.reveal(folder);
        }
    }
}

#[test]
fn interpolation_is_symmetric_and_matches_the_animated_document() {
    for smooth in [false, true] {
        assert_eq!(ease(smooth, 0.), 0.);
        assert_eq!(ease(smooth, 0.5), 0.5);
        assert_eq!(ease(smooth, 1.), 1.);
    }
    assert!(ease(true, 0.25) < ease(false, 0.25));
}
