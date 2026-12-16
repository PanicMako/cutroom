//! Update checks and transfers have their own worker and cancellation state.
//! A slow repository must never stop an edit or change its progress.
use super::transfer::{Transfer, size};
use super::*;
use module_manager::{
    Error, Installer, Updates,
    self_update::{self, Availability, Operation, Permit},
};
use std::sync::Mutex;
use std::{path::PathBuf, sync::Arc};
use ui_kit::{Kind, button, card, mark, pill};

// The only commit token is sent after eframe has actually shut down.
// Quitting early, a veto, a crash or a dropped worker aborts the handoff.
static RESTART: Mutex<Option<Permit>> = Mutex::new(None);

pub(crate) fn commit_on_exit() {
    if let Some(permit) = RESTART.lock().unwrap().take() {
        let _ = permit.commit();
    }
}

pub enum ResultMessage {
    Catalog(module_manager::Result<Updates>),
    Download(module_manager::Result<(PathBuf, Installer)>),
    Staged(Operation, module_manager::Result<Permit>),
}
#[derive(Default)]
pub struct State {
    pub offline: bool,
    pub verified: Option<Updates>,
    checking: bool,
    requested_check: bool,
    transfer: Option<Arc<Transfer>>,
    saved: Option<(PathBuf, Installer)>,
    pub(super) availability: Availability,
    staging: bool,
    ready: Option<(Operation, Permit)>,
    error: Option<Error>,
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(active) = &self.transfer {
            active.cancel();
        }
    }
}
impl State {
    pub fn busy(&self) -> bool {
        self.checking || self.transfer.is_some() || self.staging
    }
    pub fn receive(&mut self, event: ResultMessage) {
        match event {
            ResultMessage::Catalog(result) => {
                self.checking = false;
                match result {
                    Ok(updates) => {
                        self.offline = updates.offline;
                        self.verified = Some(updates);
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            ResultMessage::Staged(op, result) => {
                self.staging = false;
                match result {
                    Ok(permit) => self.ready = Some((op, permit)),
                    Err(error) => self.error = Some(error),
                }
            }
            ResultMessage::Download(result) => {
                self.transfer = None;
                match result {
                    Ok(file) => self.saved = Some(file),
                    Err(error) => self.error = Some(error),
                }
            }
        }
    }
    pub fn refresh_inventory(&mut self, inventory: &[Installed]) {
        if let Some(updates) = &mut self.verified {
            updates.editors = inventory
                .iter()
                .filter_map(|item| {
                    let installed = item.version.as_ref()?;
                    let offer = updates
                        .offers
                        .iter()
                        .find(|o| o.app == item.app && o.version > *installed)?;
                    Some(module_manager::EditorUpdate {
                        app: item.app,
                        installed: installed.clone(),
                        offered: offer.version.clone(),
                    })
                })
                .collect();
        }
    }
    pub(super) fn ensure_catalog(&mut self, bus: &Bus) {
        if !self.busy() && self.verified.is_none() && self.error.is_none() {
            self.check(bus);
        }
    }
    pub(super) fn checking(&self) -> bool {
        self.checking
    }
    pub(crate) fn locate(&mut self, bus: &Bus, folder: PathBuf) {
        if self.busy() || !self.offline {
            return;
        }
        self.checking = true;
        self.requested_check = true;
        self.error = None;
        self.verified = None;
        bus.do_work(
            "Choose the folder containing the signed editor catalog.",
            move |bus| {
                let result = Manager::standard().locate_offline(&folder);
                bus.send(Message::Updates(ResultMessage::Catalog(result)));
                Ok(())
            },
        );
    }
    pub(super) fn check(&mut self, bus: &Bus) {
        if self.busy() {
            return;
        }
        self.checking = true;
        self.error = None;
        self.verified = None;
        bus.do_work(
            "The update check stopped. Reopen Updates and try again.",
            |bus| {
                let result = Manager::standard().check_updates();
                bus.send(Message::Updates(ResultMessage::Catalog(result)));
                Ok(())
            },
        );
    }
    fn stage(&mut self, op: Operation, bus: &Bus) {
        if self.busy() || self.ready.is_some() {
            return;
        }
        self.staging = true;
        self.error = None;
        bus.do_work(
            "The update could not be prepared. Check the app folder and retry.",
            move |bus| {
                let staged = self_update::prepare(op.clone());
                bus.send(Message::Updates(ResultMessage::Staged(op, staged)));
                Ok(())
            },
        );
    }
    fn download(&mut self, installer: Installer, bus: &Bus) {
        if self.busy() {
            return;
        }
        self.error = None;
        self.saved = None;
        let active = Arc::new(Transfer::default());
        self.transfer = Some(active.clone());
        bus.do_work(
            "The download stopped. Check your connection and retry.",
            move |bus| {
                let received = Manager::standard()
                    .download_installer(&installer, |n, total| active.progress(n, total));
                bus.send(Message::Updates(ResultMessage::Download(
                    received.map(|file| (file, installer)),
                )));
                Ok(())
            },
        );
    }
}

fn system_name() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "macOS · Apple silicon",
        ("macos", _) => "macOS · Intel",
        ("windows", "aarch64") => "Windows · ARM64",
        ("windows", _) => "Windows · x64",
        ("linux", "aarch64") => "Linux · ARM64",
        _ => "Linux · x64",
    }
}

fn format_name(name: &str) -> &str {
    match name {
        "dmg" => "DMG",
        "msi" => "MSI",
        "flatpak" => "Flatpak",
        _ => name,
    }
}

fn directions(format: &str) -> &'static str {
    match format {
        "dmg" => "Quit the app, open the disk image and drag the new copy to Applications.",
        "msi" => "Quit the app, then open the Windows installer to update it.",
        "AppImage" => {
            "Quit the app. Move the new AppImage to your applications folder and open it."
        }
        "deb" => "Quit the app, then open the package in your software installer.",
        "flatpak" => "Quit the app, then open the bundle in your Flatpak software center.",
        _ => "Quit the app before installing the update.",
    }
}

impl Studio {
    pub(crate) fn restart_after_update(&mut self) {
        if let Some((_, permit)) = self.store.updates.ready.take() {
            *RESTART.lock().unwrap() = Some(permit);
            self.editors.exit_confirmed = true;
            self.bus.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub(super) fn updates_page(&mut self, ui: &mut Ui) {
        let t = self.t;
        let state = &mut self.store.updates;
        let mut reveal = None;
        let mut download = None;
        let mut update = None;
        let mut stage = None;
        if state.staging {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(heading("Preparing the signed app…", 14., t.text));
            });
            ui.label(label(
                "You can keep working. Return here to restart when you’re ready.",
                13.,
                t.muted,
            ));
            return;
        }
        if let Some((op, _)) = &state.ready {
            let verb = if op.rollback() { "Restore" } else { "Install" };
            ui.label(heading(
                format!("{verb} {} {}?", project::BRAND.name, op.version()),
                16.,
                t.text,
            ));
            ui.label(label("The replacement is verified. Save any open documents before restarting. Your projects and settings stay in place.", 13., t.muted));
            let mut restart = false;
            ui.horizontal(|ui| {
                restart = ui
                    .add_enabled_ui(self.busy.is_none(), |ui| action(ui, t, "Restart now"))
                    .inner;
                if ghost(ui, t, "Cancel") {
                    state.ready = None;
                }
            });
            if restart && self.check_drafts(true) {
                self.protect_documents(crate::documents::Transition::Restart);
            }
            return;
        }
        card(t, 15).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(40.,40.), egui::Sense::hover());
                mark(ui.painter(),r,t);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.label(heading(&project::BRAND.name, 16., t.text));
                    ui.label(label(format!("Version {}  ·  {}", env!("CARGO_PKG_VERSION"), system_name()), 12., t.muted));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.checking {
                        ui.spinner();
                        ui.label(label("Verifying catalog…", 13., t.strong));
                    } else if ui.add_enabled_ui(!state.busy(), |ui| {
                        button(ui, t, "Check for updates", Some(Icon::Restart), Kind::Primary).clicked()
                    }).inner {
                        state.requested_check = true;
                        state.check(&self.bus);
                    }
                });
            });
            ui.add_space(7.);
            if state.offline {
                ui.label(heading("Offline catalog", 13., t.strong));
                ui.label(label("This build checks a local set of editors. For a newer app, install a new build from its publisher.", 13., t.muted));
                if state.error.is_some() && !state.busy() && ghost(ui, t, "Choose editor folder…") {
                    self.bus.pick(crate::worker::Picker::Catalog);
                }
            } else {
                ui.label(heading("Signed releases", 13., t.strong));
                ui.label(label("Cutroom checks the publisher’s signature before installing updates. Your media stays on this computer.", 13., t.muted));
            }
        });
        if let Some(notice) = state.availability.notice {
            ui.label(label(notice, 13., t.strong));
        }
        if let Some(op) = &state.availability.rollback {
            ui.horizontal(|ui| {
                ui.label(label(
                    format!("Previous app version  ·  {}", op.version()),
                    13.,
                    t.text,
                ));
                if ui
                    .add_enabled_ui(!state.busy() && self.busy.is_none(), |ui| {
                        choice(ui, t, "Roll back", false)
                    })
                    .inner
                {
                    stage = Some(op.clone());
                }
            });
        }
        if let Some(error) = &state.error {
            let cause = match error {
                Error::Storage => "The update folder is unavailable. Check disk space and folder permissions.".to_owned(),
                Error::Network if state.offline => "The offline catalog is missing. Choose the signed editor folder for this build.".to_owned(),
                Error::Network => "The update service didn’t respond. Check your connection and try again.".to_owned(),
                _ => error.to_string(),
            };
            ui.label(label(cause, 13., t.warning));
        }
        if let Some(result) = &state.verified {
            ui.add_space(5.);
            ui.horizontal_wrapped(|ui| {
                if state.requested_check {
                    pill(ui, "Signature verified", t.strong);
                } else {
                    ui.label(label("Last verified catalog", 12., t.muted));
                }
                ui.label(label(
                    format!("Catalog revision {}", result.revision),
                    12.,
                    t.dim,
                ));
            });
            if let Some(first) = result.installers.first() {
                ui.label(heading(
                    format!("{} {} is available", project::BRAND.name, first.version),
                    16.,
                    t.text,
                ));
                ui.horizontal_wrapped(|ui| {
                    for installer in &result.installers {
                        let title = format!(
                            "Download {}  ·  {}",
                            format_name(installer.format),
                            size(installer.size())
                        );
                        if ui
                            .add_enabled_ui(!state.busy(), |ui| {
                                button(ui, t, &title, Some(Icon::File), Kind::Secondary).clicked()
                            })
                            .inner
                        {
                            download = Some(installer.clone());
                        }
                    }
                });
            } else if !state.offline {
                ui.label(label(
                    "No newer app release is listed for this computer.",
                    13.,
                    t.muted,
                ));
            }
            if !result.editors.is_empty() {
                line(ui, t);
                ui.label(heading("Editor updates", 15., t.text));
                for editor in &result.editors {
                    ui.horizontal(|ui| {
                        ui.label(heading(format!("{:?}", editor.app), 14., t.text));
                        ui.label(label(
                            format!("{}  →  {}", editor.installed, editor.offered),
                            12.,
                            t.muted,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled_ui(self.busy.is_none(), |ui| {
                                    choice(ui, t, "Update", false)
                                })
                                .inner
                            {
                                update = Some(editor.app);
                            }
                        });
                    });
                }
            } else {
                ui.label(label(
                    "No newer compatible editors in this catalog.",
                    13.,
                    t.muted,
                ));
            }
        }
        if let Some(active) = &state.transfer {
            active.paint(ui, t);
        }
        if let Some((saved, installer)) = &state.saved {
            line(ui, t);
            ui.label(heading("Installer verified and ready", 15., t.text));
            if state.availability.format == Some(installer.format) {
                ui.label(label(
                    "Prepare the new version in place. You decide when to restart.",
                    13.,
                    t.muted,
                ));
                if ui
                    .add_enabled_ui(!state.busy() && self.busy.is_none(), |ui| {
                        button(ui, t, "Prepare update", Some(Icon::Restart), Kind::Primary)
                            .clicked()
                    })
                    .inner
                {
                    stage = Some(Operation::install(installer));
                }
            } else {
                ui.label(label(directions(installer.format), 13., t.muted));
            }
            if button(
                ui,
                t,
                if cfg!(target_os = "macos") {
                    "Show in Finder"
                } else {
                    "Open update folder"
                },
                Some(Icon::Folder),
                Kind::Secondary,
            )
            .clicked()
            {
                reveal = saved.parent().map(std::path::Path::to_owned);
            }
        }
        if let Some(op) = stage {
            state.stage(op, &self.bus);
        }
        if let Some(installer) = download {
            state.download(installer, &self.bus);
        }
        if let Some(app) = update {
            self.request_change(app, Action::Update);
        }
        if let Some(folder) = reveal {
            self.reveal(folder);
        }
    }
}
