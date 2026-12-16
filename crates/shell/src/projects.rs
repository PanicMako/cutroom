//! Saved edits are reopened on request. Reading this list never touches a
//! removable drive or launches an editor.
use crate::{
    app::Studio,
    worker::{Import, Picker},
};
use egui::{Align, Layout, Ui};
use std::{
    fs,
    path::{Path, PathBuf},
};
use ui_kit::{Icon, Kind, button, card, ghost, heading, label, line};

/// A user-selected folder can be on removable storage. Never recreate it on
/// a different volume when the original drive is disconnected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Automatic(Option<PathBuf>),
    Selected(PathBuf),
}

/// Abbreviate only a complete home directory prefix in displayed paths.
pub(crate) fn display_path(path: &Path) -> String {
    static HOME: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let home = HOME.get_or_init(|| directories::BaseDirs::new().map(|d| d.home_dir().to_owned()));
    if let Some(relative) = home.as_ref().and_then(|home| path.strip_prefix(home).ok()) {
        return Path::new("~").join(relative).display().to_string();
    }
    path.display().to_string()
}
fn standard_folder(video: Option<&Path>, documents: Option<&Path>, home: &Path) -> PathBuf {
    video
        .or(documents)
        .unwrap_or(home)
        .join(&project::BRAND.name)
}

impl Destination {
    pub fn standard() -> Self {
        Self::Automatic(
            directories::UserDirs::new().map(|dirs| {
                standard_folder(dirs.video_dir(), dirs.document_dir(), dirs.home_dir())
            }),
        )
    }
    pub fn restore(folder: Option<PathBuf>) -> Self {
        match folder {
            Some(path) if path.is_absolute() => Self::Selected(path),
            _ => Self::standard(),
        }
    }
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Automatic(path) => path.as_deref(),
            Self::Selected(path) => Some(path),
        }
    }
    pub fn display(&self) -> String {
        self.path().map_or_else(
            || "Choose where to save new projects".to_owned(),
            display_path,
        )
    }
    /// Run on the import or folder-picker worker, including for network volumes.
    pub fn prepare(&self, inputs: &[PathBuf]) -> Result<PathBuf, &'static str> {
        const UNAVAILABLE: &str = "The project folder is unavailable. Reconnect its drive or change the folder in Projects.";
        const INVALID: &str =
            "Choose a project folder outside your footage, style references and existing edits.";
        const READ_ONLY: &str = "This folder can’t be written to. Check its permissions and free space or change the folder in Projects.";
        let path = self
            .path()
            .ok_or("Choose a folder for new edits in Projects, then import again.")?;
        let unsafe_location = |folder: &Path| {
            media_brain::reference_path(folder)
                || folder.ancestors().any(|p| {
                    p.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("cutroom"))
                })
                || inputs.iter().any(|source| {
                    source.is_dir()
                        && (folder.starts_with(source)
                            || source
                                .canonicalize()
                                .is_ok_and(|source| folder.starts_with(source)))
                })
        };
        if unsafe_location(path) {
            return Err(INVALID);
        }
        if matches!(self, Self::Automatic(_)) {
            fs::create_dir_all(path).map_err(|_| READ_ONLY)?;
        }
        let folder = path.canonicalize().map_err(|_| UNAVAILABLE)?;
        if !folder.is_dir() {
            return Err(UNAVAILABLE);
        }
        if folder != path && unsafe_location(&folder) {
            return Err(INVALID);
        }
        tempfile::NamedTempFile::new_in(&folder).map_err(|_| READ_ONLY)?;
        Ok(folder)
    }
}

#[test]
fn new_edits_prefer_video_then_documents_then_home() {
    let home = Path::new("home");
    let videos = home.join("Videos");
    let docs = home.join("Documents");
    let name = &project::BRAND.name;
    assert_eq!(
        standard_folder(Some(&videos), Some(&docs), home),
        videos.join(name)
    );
    assert_eq!(standard_folder(None, Some(&docs), home), docs.join(name));
    assert_eq!(standard_folder(None, None, home), home.join(name));
    assert!(Destination::Automatic(None).prepare(&[]).is_err());
}

#[test]
fn selecting_a_destination_preserves_other_projects_and_respects_missing_drives() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().canonicalize().unwrap();
    let folder = home.join("मेरे वीडियो");
    let chosen = Destination::Selected(folder.clone());
    assert!(chosen.prepare(&[]).is_err());
    assert!(!folder.exists());
    let generated = Destination::Automatic(Some(folder.clone()));
    assert!(generated.prepare(std::slice::from_ref(&home)).is_err());
    assert!(!folder.exists());
    assert_eq!(generated.prepare(&[]).unwrap(), folder);
    assert_eq!(chosen.prepare(&[]).unwrap(), folder);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    assert!(chosen.prepare(std::slice::from_ref(&home)).is_err());
    for sub in ["v1.cutroom/media", "style-ref"] {
        let inside = folder.join(sub);
        fs::create_dir_all(&inside).unwrap();
        assert!(Destination::Selected(inside).prepare(&[]).is_err());
    }
    fs::rename(&folder, home.join("disconnected")).unwrap();
    assert!(chosen.prepare(&[]).is_err());
    assert!(!folder.exists());
}

impl Studio {
    pub fn projects_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        let current = self.project.as_ref().map(|p| p.root.as_path());
        let mut reveal = None;
        let mut open = None;
        let mut picker = None;
        if let Some(project) = &self.project {
            ui.horizontal(|ui| {
                ui.label(heading("Current edit", 14., t.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, t, "Show folder", Some(Icon::Folder), Kind::Secondary).clicked() {
                        reveal = Some(project.root.clone());
                    }
                });
            });
            ui.add(egui::Label::new(label(display_path(&project.root), 12., t.muted)).wrap());
            ui.add_space(6.);
            line(ui, t);
        }
        ui.horizontal(|ui| {
            ui.label(heading("Save new projects to", 14., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, t, "Change folder", Some(Icon::Folder), Kind::Chip).clicked() {
                    picker = Some(Picker::Destination);
                }
                if matches!(self.preferences.destination, Destination::Selected(_))
                    && ghost(ui, t, "Use default")
                {
                    self.preferences.set_destination(None);
                }
            });
        });
        let path = self.preferences.destination.display();
        ui.add(egui::Label::new(label(&path, 13., t.muted)).truncate())
            .on_hover_text(path);
        ui.label(label("Existing projects stay where they are.", 12., t.dim));
        ui.add_space(6.);
        line(ui, t);
        ui.horizontal(|ui| {
            if button(ui, t, "Open project", Some(Icon::Folder), Kind::Primary).clicked() {
                picker = Some(Picker::Open);
            }
            if button(ui, t, "New from files", Some(Icon::File), Kind::Secondary).clicked() {
                picker = Some(Picker::Files);
            }
            if ghost(ui, t, "New from folder") {
                picker = Some(Picker::Folder);
            }
        });
        ui.add_space(5.);
        ui.horizontal(|ui| {
            ui.label(heading("Recent projects", 14., t.text));
            if !self.preferences.recent().is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ghost(ui, t, "Clear list") {
                        self.preferences.clear_recent();
                    }
                });
            }
        });
        let mut empty = true;
        for root in self
            .preferences
            .recent()
            .iter()
            .filter(|root| Some(root.as_path()) != current)
        {
            empty = false;
            let name = root.file_stem().unwrap_or_default().to_string_lossy();
            let parent = display_path(root.parent().unwrap_or(root));
            card(t, 12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - 102.);
                        ui.spacing_mut().item_spacing.y = 4.;
                        ui.add(egui::Label::new(heading(name.as_ref(), 14., t.text)).truncate());
                        ui.add(egui::Label::new(label(&parent, 12., t.dim)).truncate())
                            .on_hover_text(root.to_string_lossy());
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, t, "Reopen", Some(Icon::Arrow), Kind::Chip)
                            .accessible_name(format!("Reopen {name} in {parent}"))
                            .clicked()
                        {
                            open = Some(root.clone());
                        }
                    });
                });
            });
        }
        ui.label(label(
            if empty {
                "Other edits you open on this device will appear here."
            } else {
                "Clearing the list leaves all your projects on disk."
            },
            12.,
            t.dim,
        ));
        if let Some(path) = open {
            self.dialog = None;
            self.request_import(Import::Saved(path));
        } else if let Some(mode) = picker {
            self.dialog = None;
            self.bus.pick(mode);
        } else if let Some(path) = reveal {
            self.dialog = None;
            self.reveal(path);
        }
    }
}
