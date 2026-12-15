//! Local UI preferences belong to the viewer, never to a shared project.
use crate::{
    app::Studio,
    worker::{Bus, Message},
};
use egui::{
    Align, Align2, CursorIcon, Layout, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};
use ui_kit::*;

pub struct Preferences {
    tx: Option<mpsc::Sender<Appearance>>,
    writer: Option<thread::JoinHandle<()>>,
}

fn load(file: &Path) -> Appearance {
    fs::read(file)
        .ok()
        .and_then(|json| serde_json::from_slice(&json).ok())
        .unwrap_or_default()
}

impl Preferences {
    pub fn open(bus: Bus, light: bool) -> (Self, Palette) {
        let path = craft_adapter::ModuleHome::standard()
            .root
            .join("appearance.json");
        let mut prefs = load(&path);
        prefs.light |= light;
        let writer = Self::new(path, move || {
            bus.send(Message::Info(
                "Appearance could not be saved. Check your application data folder and try again."
                    .into(),
            ))
        });
        (writer, Palette::from_appearance(prefs))
    }
    fn new(file: PathBuf, failed: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<Appearance>();
        let writer = thread::spawn(move || {
            for setting in rx {
                if let Some(parent) = file.parent()
                    && (fs::create_dir_all(parent).is_err()
                        || project::save_json(&file, &setting).is_err())
                {
                    failed();
                }
            }
        });
        Self {
            tx: Some(tx),
            writer: Some(writer),
        }
    }
    fn save(&self, value: Appearance) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(value);
        }
    }
}
impl Drop for Preferences {
    fn drop(&mut self) {
        // Flush the final choice even when the window is immediately closed.
        self.tx.take();
        if let Some(handle) = self.writer.take() {
            let _ = handle.join();
        }
    }
}

impl Studio {
    pub fn change_appearance(&mut self, appearance: Appearance) {
        if self.t.appearance() == appearance {
            return;
        }
        self.t = Palette::from_appearance(appearance);
        self.t.apply(&self.bus.ctx);
        self.preferences.save(appearance);
        self.bus.ctx.request_repaint();
    }

    pub fn appearance_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        let mut choice = t.appearance();
        ui.horizontal(|ui| {
            ui.label(heading("Color mode", 15., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                choice.light = toggle(
                    ui,
                    t,
                    ["Dark", "Light"],
                    t.light,
                    ["Use dark surfaces", "Use light surfaces"],
                );
            });
        });
        ui.add_space(6.);
        line(ui, t);
        ui.add_space(6.);
        ui.label(heading("Theme", 15., t.text));
        ui.label(label(
            "Pick a look for Studio and the toolbar. Your choice is saved on this device.",
            13.,
            t.muted,
        ));
        ui.add_space(7.);
        ui.horizontal(|ui| {
            for theme in Theme::ALL {
                let sample = Palette::from_appearance(Appearance {
                    theme,
                    light: choice.light,
                });
                let on = theme == choice.theme;
                let (r, response) = ui.allocate_exact_size(vec2(109., 119.), Sense::click());
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, theme.name()));
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                let border = if on || response.has_focus() {
                    t.strong
                } else if response.hovered() {
                    t.dim
                } else {
                    t.edge
                };
                let p = ui.painter();
                p.rect(
                    r,
                    19,
                    sample.bg,
                    Stroke::new(if on { 2. } else { 1. }, border),
                    StrokeKind::Inside,
                );
                let bar = Rect::from_min_size(r.min + vec2(10., 12.), vec2(89., 21.));
                p.rect(
                    bar,
                    11,
                    sample.rail,
                    Stroke::new(1., sample.rail_edge),
                    StrokeKind::Inside,
                );
                highlight(
                    ui,
                    Rect::from_min_size(bar.min + vec2(3., 3.), vec2(31., 15.)),
                    sample,
                );
                for x in [45., 61., 77.] {
                    p.circle_filled(bar.left_center() + vec2(x, 0.), 3., sample.dim);
                }
                let canvas = Rect::from_min_size(r.min + vec2(10., 40.), vec2(54., 37.));
                p.rect_filled(canvas, 10, sample.selected);
                icon(p, canvas.center(), 18., Icon::Play, sample.strong);
                for (i, w) in [29., 23., 26.].into_iter().enumerate() {
                    p.rect_filled(
                        Rect::from_min_size(r.min + vec2(70., 43. + i as f32 * 12.), vec2(w, 6.)),
                        3,
                        if i == 0 { sample.accent } else { sample.edge },
                    );
                }
                let mid = pos2(r.center().x, r.bottom() - 21.);
                if on {
                    icon(p, mid - vec2(32., 0.), 15., Icon::Check, sample.strong);
                }
                p.text(
                    mid + vec2(if on { 8. } else { 0. }, 0.),
                    Align2::CENTER_CENTER,
                    theme.name(),
                    bold(13.),
                    sample.text,
                );
                if response.clicked() {
                    choice.theme = theme;
                }
            }
        });
        ui.add_space(12.);
        ui.horizontal(|ui| {
            let shortcut = if cfg!(target_os = "macos") {
                "⌘ Shift L"
            } else {
                "Ctrl Shift L"
            };
            ui.label(label(
                format!("{shortcut} switches between light and dark"),
                12.,
                t.dim,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action(ui, t, "Done") {
                    self.dialog = None;
                }
            });
        });
        self.change_appearance(choice);
    }
}

#[test]
fn rapid_changes_survive_immediate_exit_and_invalid_settings_recover() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("profile/appearance.json");
    assert_eq!(load(&file), Appearance::default());
    let prefs = Preferences::new(file.clone(), || panic!("write failed"));
    for theme in Theme::ALL {
        prefs.save(Appearance {
            theme,
            light: false,
        });
        prefs.save(Appearance { theme, light: true });
    }
    drop(prefs);
    assert_eq!(
        load(&file),
        Appearance {
            theme: Theme::Graphite,
            light: true
        }
    );
    fs::write(&file, b"{}?").unwrap();
    assert_eq!(load(&file), Appearance::default());
}
