//! Module changes release a clean editor's lease on a worker. Dirty
//! documents go through the same guard as project navigation and quit.
use crate::{
    app::{Busy, Dialog, Studio},
    worker::{Bus, Message},
};
use acp_client::{AgentAction, InstalledAgent};
use craft_adapter::{APPS, App};
use egui::{Align, Layout, Rect, ScrollArea, Ui, vec2};
use module_manager::{Action, Installed, Manager};
use ui_kit::{Icon, PERSONAS, Palette, action, choice, ghost, heading, icon, label, line};

pub(crate) mod updates;
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Editors,
    Performance,
    Agents,
    Updates,
}
#[derive(Default)]
pub struct Store {
    pub ready: bool,
    pub plus: Option<Rect>,
    pub required: Vec<App>,
    pub missing: Vec<App>,
    pub rows: Vec<Installed>,
    pub agents: Vec<InstalledAgent>,
    pub page: Page,
    pub updates: updates::State,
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
    offline: bool,
    pub notice: Option<String>,
    pub reopen: Option<App>,
}
fn tab(app: App) -> usize {
    APPS.iter().position(|a| *a == app).unwrap() + 1
}
fn purpose(n: usize) -> &'static str {
    [
        "",
        "Timeline and captions",
        "Titles and graphics",
        "Layered covers",
        "Multitrack audio",
        "Logos and icons",
        "Keyframed scenes",
    ][n]
}
fn editor_icon(ui: &mut Ui, t: Palette, n: usize, size: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let color = match n {
        2 | 6 => t.violet,
        3 => t.warning,
        4 if t.light => ui_kit::rgb("167564"),
        4 => ui_kit::rgb("75DBBB"),
        _ => t.strong,
    };
    ui.painter().rect_filled(r, 12, color.gamma_multiply(0.13));
    icon(
        ui.painter(),
        r.center(),
        size * 0.58,
        Icon::persona(n),
        color,
    );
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
            offline: manager
                .repository
                .as_ref()
                .is_none_or(module_manager::Repository::is_offline),
            reopen,
        }));
        Ok(())
    }
}
impl Studio {
    pub fn store_loaded(&mut self, inv: Inventory) {
        self.store.updates.offline = inv.offline;
        self.store.updates.refresh_inventory(&inv.rows);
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
        self.store.first_run = inv.first_run
            && self.project.is_none()
            && self.busy.is_none()
            && self.persona == 0
            && self.side
            && self.dialog.is_none();
        if self.store.first_run {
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
        if matches!(action, Action::Disable | Action::Uninstall)
            && !self.check_editor_draft(tab(app))
        {
            return;
        }
        self.store.message.clear();
        if matches!(action, Action::Uninstall) {
            self.store.confirm = Some((app, action));
            self.dialog = Some(Dialog::Store);
        } else {
            self.protect_documents(crate::documents::Transition::Module(app, action));
        }
    }
    pub(crate) fn change_module(&mut self, app: App, op: Action) {
        self.store.confirm = None;
        let n = tab(app);
        let editor = self.editors.tabs.remove(&n);
        self.editors.retired.remove(&n);
        self.editors.deferred.remove(&n);
        if self.editors.full == Some(n) {
            self.editors.full = None;
            if n == 1 {
                self.live = false;
            }
        }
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
            let op = match self.store.rows.iter().find(|m| m.app == app) {
                Some(m) if m.version.is_some() => Action::Enable,
                Some(m) if m.last_used.is_some() => Action::Reinstall,
                _ => Action::Install,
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
    /// Offer extras without covering the drop target or blocking the first import.
    pub fn tool_offer(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal(|ui| {
            ui.label(heading("Your tools", 17., t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if choice(ui, t, "Done", true) {
                    self.store.first_run = false;
                }
            });
        });
        line(ui, t);
        ScrollArea::vertical().id_salt("first-run-tools").show(ui, |ui| {
            ui.add_space(6.);
            ui.label(heading("Included", 13., t.strong));
            for i in [1, 2] {
                if self.available.contains(&i) {
                    ui.horizontal(|ui| {
                        editor_icon(ui, t, i, 34.);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.label(heading(PERSONAS[i], 14., t.text));
                            ui.label(label(purpose(i), 12., t.muted));
                        });
                    });
                }
            }
            for (section, tabs) in [("Recommended", [3, 4]), ("Optional", [5, 6])] {
                let mut first = true;
                for i in tabs {
                    let app = APPS[i - 1];
                    if !self.store.rows.iter().any(|m| m.app == app && m.version.is_none() && m.last_used.is_none()) {
                        continue;
                    }
                    if first {
                        ui.add_space(10.);
                        line(ui, t);
                        ui.label(heading(section, 13., t.strong));
                        first = false;
                    }
                    ui.horizontal(|ui| {
                        editor_icon(ui, t, i, 34.);
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 68.).max(90.));
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.label(heading(PERSONAS[i], 14., t.text));
                            ui.label(label(purpose(i), 12., t.muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if choice(ui, t, "Install", false) {
                                self.store.first_run = false;
                                self.store.page = Page::Editors;
                                self.request_change(app, Action::Install);
                            }
                        });
                    });
                }
            }
            ui.add_space(10.);
            line(ui, t);
            ui.label(label("You can start editing now. Use + in the toolbar to add or remove tools anytime.", 13., t.muted));
        });
    }
    pub fn store(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal(|ui| {
            for (page, title) in [
                (Page::Editors, "Editors"),
                (Page::Performance, "Performance"),
                (Page::Agents, "Agents"),
                (Page::Updates, "Updates"),
            ] {
                if choice(ui, t, title, self.store.page == page) && page != self.store.page {
                    self.store.page = page;
                    self.store.confirm = None;
                    self.store.remove_agent = None;
                    if self.busy != Some(Busy::Install) {
                        self.store.message.clear();
                    }
                }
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
            let text = "This removes the installed files. Your projects and settings stay on this computer.";
            ui.label(label(text, 14., t.muted));
            ui.horizontal(|ui| {
                if action(ui, t, &format!("Confirm {}", op.label().to_lowercase())) {
                    self.store.confirm = None;
                    self.protect_documents(crate::documents::Transition::Module(app, op));
                }
                if ghost(ui, t, "Cancel") {
                    self.store.confirm = None;
                }
            });
            return;
        }
        match self.store.page {
            Page::Performance => return self.performance_page(ui),
            Page::Agents => return self.store_agents(ui),
            Page::Updates => return self.updates_page(ui),
            Page::Editors => {}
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
                        editor_icon(ui, t, n, 38.);
                        ui.vertical(|ui| {
                            ui.set_max_width(340.);
                            ui.spacing_mut().item_spacing.y = 2.;
                            ui.horizontal(|ui| {
                                ui.label(heading(PERSONAS[n], 15., t.text));
                            });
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
                            ui.horizontal(|ui| {
                                ui.label(label(note, 12., t.muted));
                                if row.version.is_none() && row.last_used.is_none() {
                                    ui.label(label(format!("·  {}", purpose(n)), 12., t.dim));
                                }
                            });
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
    fn performance_page(&mut self, ui: &mut Ui) {
        use crate::appearance::SessionDelay;
        let t = self.t;
        let open = (1..PERSONAS.len())
            .filter(|&i| self.has_session(i))
            .collect::<Vec<_>>();
        ui.label(heading("Background workspaces", 14., t.text));
        if open.is_empty() {
            ui.label(label("No editors running", 13., t.muted));
        } else {
            ui.label(label(format!("{} running", open.len()), 13., t.muted));
            for n in open {
                ui.horizontal(|ui| {
                    ui.label(label(PERSONAS[n], 13., t.text));
                    let details = match self.editors.tabs[&n].status().saved {
                        Some(false) => "Unsaved changes",
                        Some(true) => "Saved",
                        None => "Ready",
                    };
                    ui.label(label(details, 12., t.muted));
                    if ghost(ui, t, "Show document") && self.check_editor_draft(n) {
                        self.resume_editor(n);
                    }
                });
            }
        }
        line(ui, t);
        ui.label(heading("Release memory after switching away", 14., t.text));
        if let Some(delay) = self.editors.idle_override {
            let setting = if delay == std::time::Duration::MAX {
                "Keep open".to_owned()
            } else {
                format!("{} min", delay.as_secs() / 60)
            };
            ui.label(label(
                format!("{setting} · Set by CUTROOM_IDLE_MINUTES at launch"),
                13.,
                t.muted,
            ));
        } else {
            ui.horizontal_wrapped(|ui| {
                for (policy, name) in [
                    (SessionDelay::Soon, "After 10 sec"),
                    (SessionDelay::Normal, "After 15 min"),
                    (SessionDelay::Never, "Keep open"),
                ] {
                    if choice(ui, t, name, self.preferences.sessions == policy) {
                        self.preferences.set_sessions(policy);
                    }
                }
            });
        }
        ui.label(label(
            "Only saved documents are released. Unsaved work stays open.",
            13.,
            t.muted,
        ));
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
