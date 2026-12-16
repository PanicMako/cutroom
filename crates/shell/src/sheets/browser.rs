//! An in-window file chooser for systems without an owned native sheet.
//! Slow directories, symlink traversal and metadata checks run on workers.
use super::{Answer, Kind, Request};
use egui::{Context, Key, ScrollArea, Ui};
use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
    sync::mpsc::{self, Receiver},
};
use ui_kit::{Palette, action, ghost, label};

enum Read {
    Listed(Vec<(PathBuf, bool)>),
    Chosen(Vec<PathBuf>),
    Exists(PathBuf),
    Failed,
}

pub(super) struct Browser {
    request: Request,
    answer: Answer,
    folder: PathBuf,
    location: String,
    name: String,
    show_hidden: bool,
    entries: Vec<(PathBuf, bool)>,
    selected: BTreeSet<PathBuf>,
    pending: Option<Receiver<Read>>,
    error: Option<&'static str>,
    replace: Option<PathBuf>,
}

fn allowed(path: &Path, filters: &[(String, Vec<String>)]) -> bool {
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    filters.is_empty()
        || filters.iter().any(|(_, types)| {
            types.is_empty()
                || types
                    .iter()
                    .any(|item| item == "*" || extension.eq_ignore_ascii_case(item))
        })
}

fn listing(folder: &Path, filters: &[(String, Vec<String>)], hidden: bool) -> Read {
    let Ok(items) = std::fs::read_dir(folder) else {
        return Read::Failed;
    };
    let mut files = Vec::new();
    for item in items.flatten() {
        if !hidden && item.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = item.path();
        let dir = path.is_dir();
        if dir || (allowed(&path, filters) && path.is_file()) {
            files.push((path, dir));
        }
    }
    files.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Read::Listed(files)
}

fn save_path(dir: &Path, name: &str, filters: &[(String, Vec<String>)]) -> Option<PathBuf> {
    let path = Path::new(name.trim());
    if !matches!(path.components().next(), Some(Component::Normal(_)))
        || path.components().count() != 1
        || path.file_name()? != path.as_os_str()
    {
        return None;
    }
    let mut target = dir.join(path);
    if target.extension().is_none()
        && let Some(ext) = filters.first().and_then(|(_, entries)| entries.first())
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
    {
        target.set_extension(ext);
    }
    Some(target)
}

impl Browser {
    pub(super) fn new(ctx: &Context, request: Request, answer: Answer) -> Self {
        let folder = request
            .directory
            .clone()
            .filter(|d| d.is_absolute())
            .or_else(std::env::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        let name = request
            .file_name
            .as_deref()
            .and_then(|s| Path::new(s).file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut browser = Self {
            request,
            answer,
            folder: folder.clone(),
            location: String::new(),
            name,
            show_hidden: false,
            entries: vec![],
            selected: BTreeSet::new(),
            pending: None,
            error: None,
            replace: None,
        };
        browser.visit(ctx, folder);
        browser
    }

    pub(super) fn finish(self, paths: Vec<PathBuf>) {
        (self.answer)(paths);
    }

    fn read(&mut self, ctx: &Context, task: impl FnOnce() -> Read + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        self.pending = Some(rx);
        self.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(task());
            wake.request_repaint();
        });
    }

    fn visit(&mut self, ctx: &Context, dir: PathBuf) {
        self.location = dir.to_string_lossy().into_owned();
        self.folder = dir.clone();
        self.entries.clear();
        self.replace = None;
        self.selected.clear();
        let filters = self.request.filters.clone();
        let hidden = self.show_hidden;
        self.read(ctx, move || listing(&dir, &filters, hidden));
    }

    fn choose(&mut self, ctx: &Context) {
        let kind = self.request.kind;
        let paths = match kind {
            Kind::Save => {
                let Some(path) = save_path(&self.folder, &self.name, &self.request.filters) else {
                    self.error = Some("Choose a file name without a folder path.");
                    return;
                };
                vec![path]
            }
            Kind::Folder if self.selected.is_empty() => vec![self.folder.clone()],
            _ => self.selected.iter().cloned().collect(),
        };
        self.read(ctx, move || {
            if paths.is_empty() {
                return Read::Failed;
            }
            match kind {
                Kind::Save if paths[0].is_dir() => Read::Failed,
                Kind::Save if paths[0].exists() => Read::Exists(paths[0].clone()),
                Kind::Save if paths[0].parent().is_some_and(Path::is_dir) => Read::Chosen(paths),
                Kind::Folder if paths[0].is_dir() => Read::Chosen(paths),
                Kind::Multiple | Kind::Open if paths.iter().all(|path| path.is_file()) => {
                    Read::Chosen(paths)
                }
                _ => Read::Failed,
            }
        });
    }

    pub(super) fn draw(&mut self, ctx: &Context, t: Palette) -> Option<Vec<PathBuf>> {
        if let Some(rx) = &self.pending {
            let read = match rx.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Read::Failed),
            };
            if let Some(read) = read {
                self.pending = None;
                match read {
                    Read::Listed(items) => self.entries = items,
                    Read::Chosen(paths) => return Some(paths),
                    Read::Exists(path) => self.replace = Some(path),
                    Read::Failed => {
                        self.error =
                            Some("Can’t open this location. Check the path and permissions.")
                    }
                }
            }
        }
        let mut result = None;
        let modal = egui::Modal::new(egui::Id::unique("file-chooser")).show(ctx, |ui| {
            ui.set_width(580.);
            let kind = self.request.kind;
            let verb = match kind {
                Kind::Save => "Save",
                Kind::Folder => "Choose folder",
                _ => "Open",
            };
            ui.label(ui_kit::heading(
                self.request.title.as_deref().unwrap_or(verb),
                16.,
                t.text,
            ));
            if let Some(path) = self.replace.clone() {
                ui.label(format!(
                    "Replace {}? This will overwrite the existing file.",
                    path.display()
                ));
                ui.horizontal(|ui| {
                    if ghost(ui, t, "Keep existing file") {
                        self.replace = None;
                    }
                    if action(ui, t, "Replace file") {
                        result = Some(vec![path]);
                    }
                });
                return;
            }
            ui.horizontal(|ui| {
                if ghost(ui, t, "Home")
                    && let Some(dir) = std::env::home_dir()
                {
                    self.visit(ctx, dir);
                }
                if ghost(ui, t, "Up")
                    && let Some(dir) = self.folder.parent()
                {
                    self.visit(ctx, dir.into());
                }
                let field =
                    ui.add(egui::TextEdit::singleline(&mut self.location).desired_width(390.));
                if ghost(ui, t, "Go")
                    || (field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                {
                    self.visit(ctx, self.folder.join(self.location.trim()));
                }
            });
            let mut visit = None;
            let mut choose = false;
            let height = (ctx.content_rect().height() - 280.).clamp(104., 320.);
            ui_kit::line(ui, t);
            if self.pending.is_some() {
                ui.spinner();
            }
            ScrollArea::vertical()
                .id_salt(&self.folder)
                .max_height(height)
                .auto_shrink([false, false])
                .show_rows(ui, 24., self.entries.len(), |ui, range| {
                    for i in range {
                        let (path, dir) = &self.entries[i];
                        let Some(name) = path.file_name() else {
                            continue;
                        };
                        let name = name.to_string_lossy();
                        let button = egui::Button::selectable(
                            self.selected.contains(path),
                            label(
                                if *dir {
                                    format!("{name}/")
                                } else {
                                    name.to_string()
                                },
                                13.,
                                t.text,
                            ),
                        )
                        .truncate();
                        let row = ui
                            .add_enabled_ui(*dir || kind != Kind::Folder, |ui| {
                                ui.add_sized([ui.available_width(), 24.], button)
                            })
                            .inner
                            .on_hover_text(path.to_string_lossy());
                        if row.clicked() {
                            if *dir && (kind != Kind::Folder || row.double_clicked()) {
                                visit = Some(path.clone());
                            } else {
                                if kind != Kind::Multiple
                                    || !ui.input(|i| i.modifiers.command || i.modifiers.ctrl)
                                {
                                    self.selected.clear();
                                }
                                if !self.selected.insert(path.clone()) {
                                    self.selected.remove(path);
                                }
                                if !dir && kind == Kind::Save {
                                    self.name = name.into_owned();
                                }
                                choose = !dir && row.double_clicked();
                            }
                        }
                    }
                });
            if let Some(dir) = visit {
                self.visit(ctx, dir);
            }
            ui_kit::line(ui, t);
            if kind == Kind::Save {
                ui.horizontal(|ui| {
                    ui.label("File name");
                    ui.text_edit_singleline(&mut self.name);
                });
            } else if kind == Kind::Multiple {
                ui.label(label(
                    format!(
                        "{} selected · Use Ctrl or Command to select several files",
                        self.selected.len()
                    ),
                    12.,
                    t.muted,
                ));
            }
            if let Some(message) = self.error {
                ui.label(label(message, 12., t.warning));
            }
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut self.show_hidden, "Show hidden files")
                    .changed()
                {
                    self.visit(ctx, self.folder.clone());
                }
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui: &mut Ui| {
                        let ready = self.pending.is_none()
                            && match kind {
                                Kind::Save => !self.name.trim().is_empty(),
                                Kind::Folder => true,
                                _ => !self.selected.is_empty(),
                            };
                        choose |= ui.add_enabled_ui(ready, |ui| action(ui, t, verb)).inner;
                        if ghost(ui, t, "Cancel") {
                            result = Some(vec![]);
                        }
                    },
                );
            });
            if choose {
                self.choose(ctx);
            }
        });
        if modal.should_close() {
            Some(vec![])
        } else {
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_filters_keep_directories_and_preserve_local_names() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        for file in ["टेक.MOV", "image.jpg", ".private.mov"] {
            std::fs::write(folder.join(file), []).unwrap();
        }
        std::fs::create_dir(folder.join("sub")).unwrap();
        let filter = vec![("Video".into(), vec!["mov".into()])];
        let Read::Listed(entries) = listing(folder, &filter, false) else {
            panic!()
        };
        assert_eq!(
            entries,
            [(folder.join("sub"), true), (folder.join("टेक.MOV"), false)]
        );
        assert_eq!(
            save_path(folder, "title", &filter),
            Some(folder.join("title.mov"))
        );
        assert_eq!(
            save_path(folder, "title.wav", &filter),
            Some(folder.join("title.wav"))
        );
        for name in ["../x", ".", "", "folder/file", "/etc/passwd", ".."] {
            assert!(save_path(folder, name, &filter).is_none());
        }
    }
}
