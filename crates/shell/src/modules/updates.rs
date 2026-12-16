//! Update checks and transfers have their own worker and cancellation state.
//! A slow repository must never stop an edit or change its progress.
use super::*;
use module_manager::{Error, Installer, Updates};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use ui_kit::{Kind, button, card, mark, pill};

pub enum ResultMessage {
    Catalog(module_manager::Result<Updates>),
    Download(module_manager::Result<PathBuf>),
}
#[derive(Default)]
struct Transfer {
    received: AtomicU64,
    cancel: AtomicBool,
    size: u64,
}
#[derive(Default)]
pub struct State {
    pub offline: bool,
    pub verified: Option<Updates>,
    checking: bool,
    transfer: Option<Arc<Transfer>>,
    saved: Option<PathBuf>,
    error: Option<Error>,
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(active) = &self.transfer {
            active.cancel.store(true, Ordering::Relaxed);
        }
    }
}
impl State {
    pub fn busy(&self) -> bool {
        self.checking || self.transfer.is_some()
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
            updates.editors.retain(|e| {
                inventory
                    .iter()
                    .any(|item| item.app == e.app && item.version.as_ref() == Some(&e.installed))
            });
        }
    }
    fn check(&mut self, bus: &Bus) {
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
    fn download(&mut self, installer: Installer, bus: &Bus) {
        if self.busy() {
            return;
        }
        self.error = None;
        self.saved = None;
        let active = Arc::new(Transfer {
            size: installer.size(),
            ..Default::default()
        });
        self.transfer = Some(active.clone());
        bus.do_work(
            "The download stopped. Check your connection and retry.",
            move |bus| {
                let received = Manager::standard().download_installer(&installer, |n, _| {
                    active.received.store(n, Ordering::Relaxed);
                    !active.cancel.load(Ordering::Relaxed)
                });
                bus.send(Message::Updates(ResultMessage::Download(received)));
                Ok(())
            },
        );
    }
}

fn size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1e9)
    } else {
        format!("{:.1} MB", bytes as f64 / 1e6)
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
    pub(super) fn updates_page(&mut self, ui: &mut Ui) {
        let t = self.t;
        let state = &mut self.store.updates;
        let mut reveal = None;
        let mut download = None;
        let mut update = None;
        card(t, 15).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(40.,40.), egui::Sense::hover());
                mark(ui.painter(),r,t);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.label(heading(&project::BRAND.name, 16., t.text));
                    ui.label(label(format!("Version {}  ·  {}", env!("CARGO_PKG_VERSION"), module_manager::platform()), 12., t.muted));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.checking {
                        ui.spinner();
                        ui.label(label("Verifying catalog…", 13., t.strong));
                    } else if ui.add_enabled_ui(!state.busy(), |ui| {
                        button(ui, t, "Check for updates", Some(Icon::Restart), Kind::Primary).clicked()
                    }).inner {
                        state.check(&self.bus);
                    }
                });
            });
            ui.add_space(7.);
            if state.offline {
                ui.label(heading("Offline catalog", 13., t.strong));
                ui.label(label("This build checks the editors included with the app. To get a newer app, install a new build from its publisher.", 13., t.muted));
            } else {
                ui.label(heading("Signed releases", 13., t.strong));
                ui.label(label("Check the publisher’s catalog on demand. App installers are verified before you open them. Your media stays on this computer.", 13., t.muted));
            }
        });
        if let Some(error) = &state.error {
            let cause = match error {
                Error::Storage => "The update folder is unavailable. Check disk space and folder permissions.".to_owned(),
                Error::Network if state.offline => "The offline catalog is missing. Reinstall the app with the bundled editor catalog.".to_owned(),
                Error::Network => "The update service didn’t respond. Check your connection and try again.".to_owned(),
                _ => error.to_string(),
            };
            ui.label(label(cause, 13., t.warning));
        }
        if let Some(result) = &state.verified {
            ui.add_space(5.);
            ui.horizontal_wrapped(|ui| {
                pill(ui, "Signature verified", t.strong);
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
                            installer.format,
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
            let bytes = active.received.load(Ordering::Relaxed);
            let fraction = bytes as f32 / active.size as f32;
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_height(6.)
                    .fill(t.accent),
            );
            ui.horizontal(|ui| {
                ui.label(label(
                    format!("{} of {}", size(bytes), size(active.size)),
                    13.,
                    t.muted,
                ));
                if active.cancel.load(Ordering::Relaxed) {
                    ui.label(label("Stopping…", 12., t.dim));
                } else if ghost(ui, t, "Stop download") {
                    active.cancel.store(true, Ordering::Relaxed);
                }
            });
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if let Some(saved) = &state.saved {
            line(ui, t);
            ui.label(heading("Installer verified and ready", 15., t.text));
            ui.label(label(
                directions(
                    saved
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default(),
                ),
                13.,
                t.muted,
            ));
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
