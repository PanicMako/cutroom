//! Module access stays off the draw thread. The user explicitly closes a warm
//! tab before its lease can be released for an update or removal.
use crate::{
    app::{Busy, Dialog, Studio},
    worker::{Bus, Message},
};
use acp_client::{AgentAction, InstalledAgent};
use craft_adapter::{APPS, App};
use egui::{Align, Layout, Rect, ScrollArea, Ui, vec2};
use module_manager::{Action, Installed, Manager};
use ui_kit::{Icon, PERSONAS, action, choice, ghost, heading, icon, label, line};

#[derive(Default)]
pub struct Store {
    pub ready: bool,
    pub plus: Option<Rect>,
    pub required: Vec<App>,
    pub missing: Vec<App>,
    pub rows: Vec<Installed>,
    pub agents: Vec<InstalledAgent>,
    pub agent_tab: bool,
    pub selected: Option<App>,
    pub confirm: Option<(App, Action)>,
    pub remove_agent: Option<String>,
    pub message: String,
    pub first_run: bool,
}
pub struct Inventory {
    pub rows: Vec<Installed>,
    pub agents: Vec<InstalledAgent>,
    pub first_run: bool,
    pub notice: Option<String>,
    pub reopen: Option<App>,
}
fn tab(app: App) -> usize {
    APPS.iter().position(|a| *a == app).unwrap() + 1
}
impl Bus {
    pub fn inventory(&self, notice: Option<String>, reopen: Option<App>) -> anyhow::Result<()> {
        let manager = Manager::standard();
        let rows = manager.inventory()?;
        let folder = acp_client::data_dir()?;
        let agents = acp_client::managed_agents(&folder)?;
        let marker = manager.home.root.join("modules-offered");
        let first_run = !marker.is_file()
            && rows.iter().any(|m| {
                matches!(m.app, App::Photo | App::Sound)
                    && m.version.is_none()
                    && m.last_used.is_none()
            });
        self.send(Message::Inventory(Inventory {
            rows,
            agents,
            notice,
            first_run,
            reopen,
        }));
        Ok(())
    }
}
impl Studio {
    pub fn store_loaded(&mut self, inv: Inventory) {
        self.store.ready = true;
        self.store.rows = inv.rows;
        self.store.agents = inv.agents;
        self.available = std::iter::once(0)
            .chain(
                self.store
                    .rows
                    .iter()
                    .filter(|m| m.enabled)
                    .map(|m| tab(m.app)),
            )
            .collect();
        if !self.available.contains(&self.persona) {
            self.switch(0);
        }
        if !self.available.contains(&1) {
            self.live = false;
        }
        if let Some(notice) = inv.notice {
            self.busy = None;
            self.store.message = notice;
            if let Some(app) = inv.reopen
                && self.available.contains(&tab(app))
            {
                self.switch(tab(app));
            }
        }
        self.store.first_run = inv.first_run;
        if inv.first_run && self.project.is_none() && self.busy.is_none() {
            self.dialog = Some(Dialog::Store);
        }
        if self.project.is_some() {
            self.check_requirements();
        }
    }
    pub fn check_requirements(&mut self) {
        if !self.store.ready {
            return;
        }
        self.store.missing = self
            .store
            .required
            .iter()
            .copied()
            .filter(|app| !self.available.contains(&tab(*app)))
            .collect();
        if !self.store.missing.is_empty() && self.dialog.is_none() {
            self.dialog = Some(Dialog::Needs);
        }
    }
    pub fn require(&mut self, apps: &[App]) -> bool {
        self.store.missing = apps
            .iter()
            .copied()
            .filter(|a| !self.available.contains(&tab(*a)))
            .collect();
        if self.store.missing.is_empty() {
            return true;
        }
        self.dialog = Some(Dialog::Needs);
        false
    }
    fn request_change(&mut self, app: App, action: Action) {
        if self.busy.is_some() {
            return;
        }
        self.store.message.clear();
        if self.editors.tabs.contains_key(&tab(app)) || matches!(action, Action::Uninstall) {
            self.store.confirm = Some((app, action));
            self.dialog = Some(Dialog::Store);
        } else {
            self.change_module(app, action);
        }
    }
    fn change_module(&mut self, app: App, op: Action) {
        self.store.confirm = None;
        let n = tab(app);
        let editor = self.editors.tabs.remove(&n);
        let reopen = (editor.is_some()
            && self.persona == n
            && !matches!(op, Action::Disable | Action::Uninstall))
        .then_some(app);
        if self.persona == n {
            self.switch(0);
        }
        self.dialog = Some(Dialog::Store);
        self.store.selected = Some(app);
        self.busy = Some(Busy::Install);
        self.progress = (format!("{} {app:?}", op.label()), 0.);
        self.store.message = format!("{} {app:?}…", op.label());
        self.bus.do_work(
            "The module store could not refresh. Check disk space and retry.",
            move |bus| {
                if let Some(mut editor) = editor {
                    editor.shutdown();
                }
                let manager = Manager::standard();
                let result = manager.apply(app, op);
                let text = match &result {
                    Ok(m) if m.version.is_none() => {
                        format!("{app:?} was removed. Project files are unchanged.")
                    }
                    Ok(m) if !m.enabled => {
                        format!("{app:?} is disabled. Enable it here to edit again.")
                    }
                    Ok(m) => format!("{app:?} {} is ready.", m.version.as_ref().unwrap()),
                    Err(error) => error.to_string(),
                };
                bus.inventory(Some(text), if result.is_ok() { reopen } else { None })
            },
        );
    }
    fn change_agent(&mut self, id: String, op: AgentAction) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Install);
        self.store.remove_agent = None;
        if self.agent == id && op != AgentAction::Enable {
            self.agent = "rules".into();
        }
        self.bus.do_work(
            "Could not change this agent. Finish its active task and retry.",
            move |bus| {
                acp_client::manage_agent(&acp_client::data_dir()?, &id, op)?;
                bus.send(Message::Agents(acp_client::discover()?));
                bus.inventory(
                    Some(
                        match op {
                            AgentAction::Enable => "The agent is available in the picker.",
                            AgentAction::Disable => "The agent is disabled.",
                            AgentAction::Uninstall => {
                                "The adapter was removed. Your CLI login is unchanged."
                            }
                        }
                        .into(),
                    ),
                    None,
                )
            },
        );
    }
    pub fn needs(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(label("You can still play exported movies. Install or enable the editors below to make changes.",14.,t.muted));
        ui.add_space(12.);
        for app in self.store.missing.clone() {
            let capability = match app {
                App::Video => "the timeline",
                App::Motion => "these graphics",
                App::Photo => "these covers",
                App::Sound => "this mix",
                App::Vector => "this artwork",
                App::Animation => "these scenes",
            };
            let op = if self
                .store
                .rows
                .iter()
                .any(|m| m.app == app && m.version.is_some())
            {
                Action::Enable
            } else {
                Action::Install
            };
            if ghost(
                ui,
                t,
                &format!("{} {app:?} to edit {capability}", op.label()),
            ) {
                self.request_change(app, op);
            }
        }
        ui.add_space(12.);
        if action(ui, t, "Keep viewing") {
            self.dialog = None;
        }
    }
    pub fn store(&mut self, ui: &mut Ui) {
        let t = self.t;
        if self.store.first_run {
            self.store.first_run = false;
            self.store.message =
                "Add Photo for editable covers and Sound for multitrack mixes now or later.".into();
            self.bus.do_work(
                "The offer could not be saved. Reopen Modules to retry.",
                |_| {
                    project::atomic_write(
                        &Manager::standard().home.root.join("modules-offered"),
                        b"1",
                    )
                },
            );
        }
        ui.horizontal(|ui| {
            if choice(ui, t, "Editors", !self.store.agent_tab) {
                self.store.agent_tab = false;
            }
            if choice(ui, t, "Agents", self.store.agent_tab) {
                self.store.agent_tab = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ghost(ui, t, "Done") {
                    self.dialog = None;
                    self.store.confirm = None;
                    self.store.remove_agent = None;
                }
            });
        });
        line(ui, t);
        if !self.store.message.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if self.busy == Some(Busy::Install) {
                    ui.spinner();
                }
                ui.label(label(&self.store.message, 13., t.strong));
            });
            ui.add_space(6.);
        }
        if let Some((app, op)) = self.store.confirm.clone() {
            ui.label(heading(format!("{} {app:?}?", op.label()), 18., t.text));
            let text = if self.editors.tabs.contains_key(&tab(app)) {
                "Save open work first. This closes the editor before changing its files."
            } else {
                "This removes the installed files. Your projects and settings stay on this computer."
            };
            ui.label(label(text, 14., t.muted));
            ui.horizontal(|ui| {
                if action(ui, t, &format!("Confirm {}", op.label().to_lowercase())) {
                    self.change_module(app, op);
                }
                if ghost(ui, t, "Cancel") {
                    self.store.confirm = None;
                }
            });
            return;
        }
        if self.store.agent_tab {
            self.store_agents(ui);
            return;
        }
        let height = (ui.ctx().content_rect().height() - 240.).clamp(290., 520.);
        ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, true])
            .id_salt("editor-list")
            .show(ui, |ui| {
                for row in self.store.rows.clone() {
                    let n = tab(row.app);
                    let expanded = self.store.selected == Some(row.app);
                    ui.horizontal(|ui| {
                        ui.set_min_height(54.);
                        let (r, _) = ui.allocate_exact_size(vec2(28., 32.), egui::Sense::hover());
                        icon(ui.painter(), r.center(), 22., Icon::persona(n), t.strong);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.;
                            ui.label(heading(PERSONAS[n], 15., t.text));
                            let note = match row.version.as_ref() {
                                Some(version) => format!(
                                    "{}  ·  {version}",
                                    if !row.enabled {
                                        "Disabled"
                                    } else if row.bundled {
                                        "Included"
                                    } else {
                                        "Installed"
                                    }
                                ),
                                None if row.last_used.is_some() => {
                                    "Removed  ·  project files kept".into()
                                }
                                None if n <= 2 => "Default editor".into(),
                                None if n <= 4 => "Recommended".into(),
                                None => "Optional".into(),
                            };
                            ui.label(label(note, 12., t.muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if row.version.is_none() {
                                let op = row.actions()[0].clone();
                                if choice(ui, t, op.label(), false) {
                                    self.request_change(row.app, op);
                                }
                            } else {
                                if choice(ui, t, if expanded { "Less" } else { "Manage" }, expanded)
                                {
                                    self.store.selected = (!expanded).then_some(row.app);
                                    self.store.message.clear();
                                }
                                if row.enabled {
                                    if ghost(ui, t, "Open") {
                                        self.switch(n);
                                    }
                                } else if ghost(ui, t, "Enable") {
                                    self.request_change(row.app, Action::Enable);
                                }
                            }
                        });
                    });
                    if expanded && row.version.is_some() {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(34.);
                            for op in row.actions() {
                                if choice(ui, t, op.label(), false) {
                                    self.request_change(row.app, op);
                                }
                            }
                        });
                        if let Some(version) = &row.previous {
                            ui.label(label(
                                format!("Rollback version  ·  {version}"),
                                12.,
                                t.muted,
                            ));
                        }
                        ui.add_space(5.);
                    }
                    line(ui, t);
                }
            });
        ui.label(label("Updates are verified before activation. The previous version stays available for rollback.",12.,t.muted));
    }
    fn store_agents(&mut self, ui: &mut Ui) {
        let t = self.t;
        if let Some(id) = self.store.remove_agent.clone() {
            ui.label(heading("Remove this adapter?", 17., t.text));
            ui.label(label(
                "Your own CLI and its login stay on this computer.",
                13.,
                t.muted,
            ));
            ui.horizontal(|ui| {
                if action(ui, t, "Confirm uninstall") {
                    self.change_agent(id, AgentAction::Uninstall);
                }
                if ghost(ui, t, "Cancel") {
                    self.store.remove_agent = None;
                }
            });
            return;
        }
        ui.label(label(
            "Registry adapters are managed here. Tools found on PATH stay under your control.",
            13.,
            t.muted,
        ));
        ScrollArea::vertical()
            .max_height(290.)
            .id_salt("managed-agents")
            .show(ui, |ui| {
                for row in self.store.agents.clone() {
                    ui.horizontal(|ui| {
                        ui.label(heading(&row.agent.name, 14., t.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ghost(ui, t, "Uninstall") {
                                self.store.remove_agent = Some(row.agent.id.clone());
                            }
                            if choice(ui, t, if row.enabled { "Disable" } else { "Enable" }, false)
                            {
                                self.change_agent(
                                    row.agent.id.clone(),
                                    if row.enabled {
                                        AgentAction::Disable
                                    } else {
                                        AgentAction::Enable
                                    },
                                );
                            }
                        });
                    });
                }
            });
        if action(ui, t, "Add agent") && self.busy.is_none() {
            self.dialog = Some(Dialog::Agents);
            self.bus.do_work(
                "The registry is unavailable. Check your connection and retry.",
                |bus| {
                    bus.send(Message::Catalog(
                        acp_client::Registry::load(&acp_client::data_dir()?)?.agents,
                    ));
                    Ok(())
                },
            );
        }
    }
}
