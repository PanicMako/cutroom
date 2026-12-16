//! Local UI preferences belong to the viewer, never to a shared project.
use crate::{
    app::Studio,
    projects::Destination,
    worker::{Bus, Message},
};
use egui::{
    Align, Align2, CursorIcon, Layout, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};
use media_brain::Speech;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};
use ui_kit::*;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct WorkspaceLayout {
    pub pro: bool,
    pub panel_hidden: bool,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionDelay {
    Soon,
    #[default]
    Normal,
    Never,
}
impl SessionDelay {
    pub fn limit(self) -> std::time::Duration {
        use std::time::Duration;
        match self {
            Self::Soon => Duration::from_secs(10),
            Self::Normal => craft_host::IDLE_LIMIT,
            Self::Never => Duration::MAX,
        }
    }
}
enum Setting {
    Appearance(Appearance),
    Layout(WorkspaceLayout),
    Recent(Vec<PathBuf>),
    Destination(Option<PathBuf>),
    Speech(Speech),
    Sessions(SessionDelay),
}
const RECENT_LIMIT: usize = 6;
pub struct Preferences {
    tx: Option<mpsc::Sender<Setting>>,
    writer: Option<thread::JoinHandle<()>>,
    recent: Vec<PathBuf>,
    pub speech: Speech,
    pub sessions: SessionDelay,
    pub destination: Destination,
}

fn read_setting<T: serde::de::DeserializeOwned + Default>(file: &Path) -> T {
    fs::read(file)
        .ok()
        .and_then(|json| serde_json::from_slice(&json).ok())
        .unwrap_or_default()
}
fn load(file: &Path) -> Appearance {
    read_setting(file)
}

impl Preferences {
    pub fn open(bus: Bus, light: bool) -> (Self, Palette, WorkspaceLayout) {
        let path = craft_adapter::ModuleHome::standard()
            .root
            .join("appearance.json");
        let mut prefs = load(&path);
        let layout = read_setting(&path.with_file_name("layout.json"));
        prefs.light |= light;
        let writer = Self::new(path, move || {
            bus.send(Message::Info(
                "Your settings could not be saved. Check your application data folder and try again."
                    .into(),
            ))
        });
        (writer, Palette::from_appearance(prefs), layout)
    }
    fn new(file: PathBuf, failed: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<Setting>();
        let recent_file = file.with_file_name("recent.json");
        let destination_file = file.with_file_name("project-folder.json");
        let destination = Destination::restore(read_setting(&destination_file));
        let speech_file = file.with_file_name("speech.json");
        let speech = read_setting(&speech_file);
        let session_file = file.with_file_name("sessions.json");
        let sessions = read_setting(&session_file);
        let mut recent: Vec<PathBuf> = read_setting(&recent_file);
        recent.retain(|path| path.is_absolute());
        recent.truncate(RECENT_LIMIT);
        let writer = thread::spawn(move || {
            let layout = file.with_file_name("layout.json");
            for setting in rx {
                if let Some(parent) = file.parent()
                    && (fs::create_dir_all(parent).is_err()
                        || match setting {
                            Setting::Appearance(value) => project::save_json(&file, &value),
                            Setting::Layout(value) => project::save_json(&layout, &value),
                            Setting::Recent(paths) => project::save_json(&recent_file, &paths),
                            Setting::Destination(path) => {
                                project::save_json(&destination_file, &path)
                            }
                            Setting::Speech(value) => project::save_json(&speech_file, &value),
                            Setting::Sessions(value) => project::save_json(&session_file, &value),
                        }
                        .is_err())
                {
                    failed();
                }
            }
        });
        Self {
            tx: Some(tx),
            writer: Some(writer),
            recent,
            destination,
            speech,
            sessions,
        }
    }
    pub fn set_destination(&mut self, path: Option<PathBuf>) {
        self.destination = Destination::restore(path.clone());
        if let Some(tx) = &self.tx {
            let _ = tx.send(Setting::Destination(path));
        }
    }
    pub fn set_sessions(&mut self, value: SessionDelay) {
        self.sessions = value;
        if let Some(tx) = &self.tx {
            let _ = tx.send(Setting::Sessions(value));
        }
    }
    fn set_speech(&mut self, value: Speech) {
        self.speech = value;
        if let Some(tx) = &self.tx {
            let _ = tx.send(Setting::Speech(value));
        }
    }
    pub fn recent(&self) -> &[PathBuf] {
        &self.recent
    }
    fn save_recent(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Setting::Recent(self.recent.clone()));
        }
    }
    pub fn remember(&mut self, path: &Path) {
        if !path.is_absolute()
            || path.to_str().is_none()
            || self.recent.first().is_some_and(|p| p == path)
        {
            return;
        }
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(RECENT_LIMIT);
        self.save_recent();
    }
    pub fn clear_recent(&mut self) {
        self.recent.clear();
        self.save_recent();
    }
    fn save(&self, value: Appearance) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Setting::Appearance(value));
        }
    }
    pub fn layout(&self, pro: bool, side: bool) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Setting::Layout(WorkspaceLayout {
                pro,
                panel_hidden: !side,
            }));
        }
    }
}

pub fn speech_name(mode: Speech) -> &'static str {
    match mode {
        Speech::English => "English",
        Speech::Multilingual => "Auto-detect",
        Speech::Hindi => "Hindi",
        Speech::Sidecars => "Subtitles only",
    }
}

#[test]
fn selected_project_folder_survives_relaunch_until_reset() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("appearance.json");
    let open = || Preferences::new(path.clone(), || panic!("write failed"));
    let folder = dir.path().join("नयी फ़िल्म");
    open().set_destination(Some(folder.clone()));
    let mut saved = open();
    assert_eq!(saved.destination, Destination::Selected(folder.clone()));
    assert!(!folder.exists());
    saved.clear_recent();
    drop(saved);
    assert_eq!(open().destination.path(), Some(folder.as_path()));
    open().set_destination(None);
    assert_eq!(open().destination, Destination::standard());
    project::save_json(&dir.path().join("project-folder.json"), &"relative").unwrap();
    assert_eq!(open().destination, Destination::standard());
}

#[test]
fn recent_projects_are_local_bounded_and_clearable_without_deleting_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("appearance.json");
    let project = dir.path().join("पहली झलक.cutroom");
    std::fs::create_dir(&project).unwrap();
    let open = || Preferences::new(path.clone(), || panic!("write failed"));
    let mut settings = open();
    for n in 0..12 {
        settings.remember(&dir.path().join(format!("launch {n}.cutroom")));
    }
    settings.remember(&project);
    settings.remember(&dir.path().join("launch 10.cutroom"));
    settings.remember(&project);
    settings.remember(Path::new("relative"));
    drop(settings);
    let mut settings = open();
    assert_eq!(settings.recent().len(), RECENT_LIMIT);
    assert_eq!(settings.recent()[0], project);
    assert_eq!(settings.recent()[1], dir.path().join("launch 10.cutroom"));
    assert_eq!(settings.recent()[2], dir.path().join("launch 11.cutroom"));
    settings.clear_recent();
    drop(settings);
    assert!(open().recent().is_empty() && project.exists());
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
    pub fn speech_options(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(heading("Speech for new projects", 15., t.text));
        ui.horizontal_wrapped(|ui| {
            for mode in [
                Speech::English,
                Speech::Hindi,
                Speech::Multilingual,
                Speech::Sidecars,
            ] {
                if choice(ui, t, speech_name(mode), self.preferences.speech == mode) {
                    self.preferences.set_speech(mode);
                }
            }
        });
        let hint = match self.preferences.speech {
            Speech::English => "English audio. The first transcription downloads a 148 MB model.",
            Speech::Multilingual => {
                "Detect the language locally. The first transcription downloads a 148 MB model."
            }
            Speech::Hindi => {
                "Hindi in Devanagari. The first transcription downloads a 190 MB model."
            }
            Speech::Sidecars => {
                "Use matching SRT or WebVTT files. Other clips stay uncaptioned. No download."
            }
        };
        ui.label(label(hint, 13., t.muted));
    }
    pub fn speech_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        self.speech_options(ui);
        ui.add_space(6.);
        ui.label(label(
            "Audio stays on this device. For exact wording, put a subtitle file next to your clip, like take.mp4 and take.srt.",
            13., t.muted,
        ));
        ui.add_space(8.);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(15., 15.), Sense::hover());
            icon(ui.painter(), r.center(), 15., Icon::Lock, t.dim);
            ui.label(label("Local processing", 12., t.dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action(ui, t, "Done") {
                    self.dialog = None;
                }
            });
        });
    }
    pub fn show_panel(&mut self, visible: bool) {
        if self.side != visible {
            self.side = visible;
            self.preferences.layout(self.pro, self.side);
        }
    }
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
        ui.horizontal(|ui| {
            ui.label(heading("Agent panel", 15., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let hide = toggle(
                    ui,
                    t,
                    ["Show", "Hide"],
                    !self.side,
                    [
                        "Show messages and editing controls",
                        "Give your project more room",
                    ],
                );
                self.show_panel(!hide);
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
        ui.add_space(6.);
        line(ui, t);
        ui.add_space(6.);
        self.speech_options(ui);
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
    let mut prefs = Preferences::new(file.clone(), || panic!("write failed"));
    assert_eq!(prefs.speech, Speech::English);
    assert_eq!(prefs.sessions.limit(), craft_host::IDLE_LIMIT);
    prefs.set_sessions(SessionDelay::Never);
    prefs.set_sessions(SessionDelay::Soon);
    prefs.set_speech(Speech::Hindi);
    prefs.set_speech(Speech::Sidecars);
    for theme in Theme::ALL {
        prefs.layout(false, true);
        prefs.save(Appearance {
            theme,
            light: false,
        });
        prefs.save(Appearance { theme, light: true });
    }
    prefs.layout(true, false);
    drop(prefs);
    let reopen = || Preferences::new(file.clone(), || panic!("write failed"));
    assert_eq!(reopen().speech, Speech::Sidecars);
    assert_eq!(reopen().sessions.limit().as_secs(), 10);
    fs::write(file.with_file_name("sessions.json"), b"broken").unwrap();
    assert_eq!(reopen().sessions, SessionDelay::Normal);
    fs::write(file.with_file_name("speech.json"), b"not a model").unwrap();
    assert_eq!(reopen().speech, Speech::English);
    let layout_file = file.with_file_name("layout.json");
    let layout: WorkspaceLayout = read_setting(&layout_file);
    assert!(layout.pro && layout.panel_hidden);
    fs::write(&layout_file, b"bad json").unwrap();
    assert_eq!(
        read_setting::<WorkspaceLayout>(&layout_file),
        WorkspaceLayout::default()
    );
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
