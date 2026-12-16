//! Keep registry requests separate from project tasks. A late response must
//! never cancel an edit, reset its approvals or change provider consent.
use crate::{
    app::{Busy, Dialog, Studio},
    worker::Message,
};
use acp_client::{Agent, AgentProblem, Detected, Entry, InstalledAgent, Registry};
use anyhow::Result;
use egui::{Align, Layout, ScrollArea, TextEdit, Ui};
use ui_kit::{Icon, Kind, button, choice, heading, label};

#[derive(Default)]
pub struct Setup {
    entries: Vec<Entry>,
    query: String,
    pub loading: bool,
    pub notice: Option<Result<String, String>>,
}

pub enum Request {
    Provider(String),
    Package(Entry),
}

pub struct Installation {
    agent: Agent,
    detected: Vec<Detected>,
    managed: Vec<InstalledAgent>,
}

const REGISTRY_ERROR: &str = "The agent list is unavailable. Check your connection and retry.";
const INSTALL_ERROR: &str =
    "Cutroom could not install the adapter. Check your connection and free space, then retry.";

fn install(request: Request) -> Result<Installation, String> {
    let folder = acp_client::data_dir()
        .map_err(|_| "Cutroom could not open its agent folder. Check your file permissions.")?;
    let entry = match request {
        Request::Provider(id) => Registry::load(&folder)
            .map_err(|_| REGISTRY_ERROR)?
            .entry(&id)
            .cloned()
            .ok_or("This adapter is unavailable. Choose Add agent to see available packages.")?,
        Request::Package(entry) => entry,
    };
    let agent = entry.install(&folder).map_err(install_guidance)?;
    // Publish one complete result before enabling Select or the next task.
    // A delayed inventory error must not interrupt an unrelated edit.
    let refresh = "The adapter was installed. Reopen Cutroom to refresh the agent list.";
    Ok(Installation {
        agent,
        detected: acp_client::discover().map_err(|_| refresh)?,
        managed: acp_client::managed_agents(&folder).map_err(|_| refresh)?,
    })
}

fn install_guidance(error: anyhow::Error) -> String {
    error
        .downcast_ref::<AgentProblem>()
        .map_or_else(|| INSTALL_ERROR.to_owned(), ToString::to_string)
}

impl Setup {
    fn results(&self) -> impl Iterator<Item = &Entry> {
        let query = self.query.trim().to_lowercase();
        self.entries.iter().filter(move |entry| {
            entry.name.to_lowercase().contains(&query) || entry.id.to_lowercase().contains(&query)
        })
    }

    #[cfg(feature = "gpu-tests")]
    pub fn only_package(&self, id: &str) -> bool {
        let mut results = self.results();
        results
            .next()
            .is_some_and(|entry| entry.id == id && entry.can_install())
            && results.next().is_none()
    }

    pub fn loaded(&mut self, result: Option<Vec<Entry>>) {
        self.loading = false;
        match result {
            Some(entries) => {
                self.entries = entries
                    .into_iter()
                    .filter(|a| !matches!(a.id.as_str(), "mock" | "mock-agent" | "auto" | "rules"))
                    .collect();
                self.entries
                    .sort_by_key(|a| match acp_client::canonical_id(&a.id) {
                        "codex" => 0,
                        "claude" => 1,
                        _ => 2,
                    });
            }
            None => self.notice = Some(Err(REGISTRY_ERROR.to_owned())),
        }
    }
}

impl Studio {
    pub fn load_agents(&mut self) {
        if self.setup.loading {
            return;
        }
        self.setup.loading = true;
        self.setup.notice = None;
        let bus = self.bus.clone();
        tokio::task::spawn_blocking(move || {
            let entries = acp_client::data_dir()
                .and_then(|folder| Registry::load(&folder))
                .ok()
                .map(|registry| registry.agents);
            bus.send(Message::Catalog(entries));
        });
    }

    pub fn install_adapter(&mut self, request: Request) {
        if self.busy.is_some() || self.setup.loading {
            return;
        }
        self.setup.notice = None;
        self.busy = Some(Busy::Install);
        let bus = self.bus.clone();
        tokio::task::spawn_blocking(move || bus.send(Message::Installed(install(request))));
    }

    pub fn adapter_installed(&mut self, result: Result<Installation, String>) {
        self.busy = None;
        let Installation {
            agent,
            detected,
            managed,
        } = match result {
            Ok(installation) => installation,
            Err(message) => {
                self.setup.notice = Some(Err(message.clone()));
                if self.dialog != Some(Dialog::Agents) {
                    self.error = Some(message);
                }
                return;
            }
        };
        // Keep the picker open. Installation never grants permission to send project text.
        if let Some(crate::chat::AdapterStatus::Checking(stop)) =
            self.agent_checks.remove(&agent.id)
        {
            stop.cancel();
        }
        self.discovered(detected);
        self.store.agents = managed;
        self.status = format!(
            "{} installed. Check the connection, then choose Select.",
            agent.name
        );
        self.setup = Setup {
            notice: Some(Ok(self.status.clone())),
            ..Default::default()
        };
    }

    pub fn registry_picker(&mut self, ui: &mut Ui) {
        let t = self.t;
        if self.setup.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(label("Loading the agent list…", 13., t.muted));
            });
            return;
        }
        if self.setup.entries.is_empty() {
            if button(ui, t, "Add agent", Some(Icon::Plus), Kind::Secondary).clicked() {
                self.load_agents();
            }
            return;
        }
        let hide = ui
            .horizontal(|ui| {
                ui.label(heading("ACP Registry", 14., t.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    button(ui, t, "Hide registry", None, Kind::Ghost).clicked()
                })
                .inner
            })
            .inner;
        if hide {
            self.setup = Setup::default();
            return;
        }
        let search = ui.add(
            TextEdit::singleline(&mut self.setup.query)
                .desired_width(f32::INFINITY)
                .hint_text("Search the ACP Registry"),
        );
        let mut install = None;
        // A short list and a failed search should not move the search field.
        // Reserve whole rows and keep Install clear of the overlay scrollbar.
        let rows = if ui.ctx().content_rect().height() < 760. {
            3.
        } else {
            6.
        };
        let height = rows * 26. + (rows - 1.) * ui.spacing().item_spacing.y;
        let mut list = ScrollArea::vertical()
            .id_salt("agent-registry")
            .max_height(height)
            .auto_shrink([false, false]);
        if search.changed() {
            list = list.vertical_scroll_offset(0.);
        }
        list.show(ui, |ui| {
            ui.set_max_width((ui.available_width() - 12.).max(1.));
            let mut found = false;
            for entry in self.setup.results() {
                found = true;
                ui.push_id(&entry.id, |ui| {
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 188.).max(80.);
                        ui.allocate_ui(egui::vec2(width, 26.), |ui| {
                            let title = format!("{}  ·  {}", entry.name, entry.version);
                            ui.add(egui::Label::new(label(&title, 13., t.text)).truncate())
                                .on_hover_text(title);
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if entry.can_install() {
                                if choice(ui, t, "Install", false) {
                                    install = Some(entry.clone());
                                }
                                ui.label(label(entry.runtime_hint(), 12., t.muted));
                            } else {
                                ui.label(label(entry.runtime_hint(), 12., t.muted))
                                    .on_hover_text("No verified package for this computer. Install the adapter separately and register it in agents/custom.json.");
                            }
                        });
                    });
                });
            }
            if !found {
                ui.label(label("No matching agents. Try another name.", 13., t.muted));
            }
        });
        if let Some(entry) = install {
            self.install_adapter(Request::Package(entry));
        }
    }
}

#[test]
fn registry_setup_prioritizes_supported_providers_and_hides_reserved_names() {
    let mut setup = Setup {
        loading: true,
        ..Default::default()
    };
    let entries = [
        "mock",
        "other",
        "claude-acp",
        "rules",
        "codex-acp",
        "mock-agent",
        "auto",
    ]
    .into_iter()
    .map(|id| Entry {
        id: id.into(),
        name: id.into(),
        version: "1.0.0".into(),
        description: String::new(),
        distribution: Default::default(),
    })
    .collect();
    setup.loaded(Some(entries));
    assert!(!setup.loading);
    assert!(setup.notice.is_none());
    assert_eq!(
        setup
            .entries
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        ["codex-acp", "claude-acp", "other"]
    );
    setup.loaded(None);
    assert_eq!(setup.entries.len(), 3);
    assert_eq!(setup.notice, Some(Err(REGISTRY_ERROR.into())));
    assert_eq!(
        install_guidance(anyhow::anyhow!("private details")),
        INSTALL_ERROR
    );
}
