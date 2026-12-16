//! The application owns every file picker, including a synchronous request
//! made by an editor. Only the selecting user can return paths to that editor.
use crate::{app::Studio, worker::Picker};
use craft_host::{SheetKind as Kind, SheetRequest as Request};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

mod browser;
type Answer = Box<dyn FnOnce(Vec<PathBuf>) + Send>;

#[derive(Default)]
pub struct Sheets {
    pending: Option<Picker>,
    native: Arc<AtomicBool>,
    browser: Option<browser::Browser>,
}

impl Sheets {
    pub fn request(&mut self, mode: Picker) {
        if !self.active() {
            self.pending = Some(mode);
        }
    }

    pub fn active(&self) -> bool {
        self.native.load(Ordering::Acquire) || self.browser.is_some()
    }

    pub fn draw(&mut self, ctx: &egui::Context, t: ui_kit::Palette) {
        if let Some(browser) = self.browser.as_mut()
            && let Some(paths) = browser.draw(ctx, t)
        {
            self.browser.take().unwrap().finish(paths);
        }
    }

    fn present(&mut self, frame: &eframe::Frame, ctx: egui::Context, req: Request, answer: Answer) {
        // A missing portal makes rfd launch an unparented helper on Linux.
        // Use the host's egui chooser under both X11 and Wayland.
        if cfg!(target_os = "linux")
            || std::env::var_os("CUTROOM_PANE_PICKER").is_some()
            || frame.winit_window().is_none()
        {
            self.browser = Some(browser::Browser::new(&ctx, req, answer));
            return;
        }
        let mut dialog = rfd::AsyncFileDialog::new().set_parent(frame);
        if let Some(title) = req.title {
            dialog = dialog.set_title(title);
        }
        if let Some(folder) = req.directory {
            dialog = dialog.set_directory(folder);
        }
        if let Some(name) = req.file_name {
            dialog = dialog.set_file_name(name);
        }
        for (label, extensions) in req.filters {
            dialog = dialog.add_filter(label, &extensions);
        }
        // Construct the native sheet on the main thread. Await it elsewhere.
        type Selection<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send>>;
        let response: Selection<Vec<rfd::FileHandle>> = match req.kind {
            Kind::Multiple => {
                let files = dialog.pick_files();
                Box::pin(async move { files.await.unwrap_or_default() })
            }
            _ => {
                let file: Selection<Option<rfd::FileHandle>> = match req.kind {
                    Kind::Open => Box::pin(dialog.pick_file()),
                    Kind::Folder => Box::pin(dialog.pick_folder()),
                    Kind::Save => Box::pin(dialog.save_file()),
                    _ => unreachable!(),
                };
                Box::pin(async move { file.await.into_iter().collect() })
            }
        };
        let open = self.native.clone();
        open.store(true, Ordering::Release);
        tokio::spawn(async move {
            let files = response.await;
            open.store(false, Ordering::Release);
            answer(
                files
                    .into_iter()
                    .map(|file| file.path().to_owned())
                    .collect(),
            );
            ctx.request_repaint();
        });
    }
}

fn request(mode: Picker) -> Request {
    let (kind, title, extensions): (_, _, &[&str]) = match mode {
        Picker::Catalog => (Kind::Folder, "Choose the signed editor folder", &[]),
        Picker::Destination => (Kind::Folder, "Save new projects to", &[]),
        Picker::Folder => (Kind::Folder, "Add a folder", &[]),
        Picker::Open => (Kind::Folder, "Open a Cutroom project", &[]),
        Picker::StyleFolder => (Kind::Folder, "Choose a reference folder", &[]),
        Picker::Files => (Kind::Multiple, "Add files", &[]),
        Picker::Voice => (
            Kind::Open,
            "Choose your own recording",
            &["wav", "m4a", "flac", "mp3", "aiff", "ogg", "aac"],
        ),
        Picker::Logo => (Kind::Open, "Choose a logo", &["png", "jpg", "jpeg"]),
        Picker::Lut => (Kind::Open, "Choose a 3D color lookup table", &["cube"]),
        Picker::Analytics => (Kind::Open, "Choose retention data", &["csv"]),
        Picker::Script => (Kind::Open, "Choose a script", &["md", "txt"]),
        Picker::Style => (
            Kind::Multiple,
            "Choose reference videos",
            &["mp4", "mov", "mkv", "webm"],
        ),
    };
    Request {
        kind,
        title: Some(title.into()),
        filters: if extensions.is_empty() {
            vec![]
        } else {
            vec![(
                title.into(),
                extensions.iter().map(|s| (*s).to_owned()).collect(),
            )]
        },
        ..Default::default()
    }
}

impl Studio {
    pub fn editor_sheets(&mut self, frame: &eframe::Frame) {
        if self.editors.minimized || self.sheets.active() {
            return;
        }
        if let Some(mode) = self.sheets.pending.take() {
            let bus = self.bus.clone();
            self.sheets.present(
                frame,
                bus.ctx.clone(),
                request(mode),
                Box::new(move |files| bus.picked(mode, files)),
            );
            return;
        }
        if self.dialog.is_some() || !self.full_editor() {
            return;
        }
        let Some(editor) = self.editors.tabs.get(&self.persona) else {
            return;
        };
        let Some(mut sheet) = editor.take_sheet() else {
            return;
        };
        if sheet.request.kind == Kind::Error {
            self.status = format!(
                "{} couldn’t finish that action. Check the file and its permissions, then try again.",
                ui_kit::PERSONAS[self.persona]
            );
            sheet.respond(Vec::new());
            return;
        }
        let request = std::mem::take(&mut sheet.request);
        self.sheets.present(
            frame,
            self.bus.ctx.clone(),
            request,
            Box::new(move |paths| sheet.respond(paths)),
        );
    }
}
