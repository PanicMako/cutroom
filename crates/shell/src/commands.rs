//! Shared actions for the application menu, shortcut list and keyboard.
use crate::{
    app::{Dialog, Studio, shortcut},
    documents::Transition,
    panels::{Edge, Tab},
    worker::Picker,
};
use egui::{Align, Context, Key, Layout, Popup, Ui, vec2};
use ui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Open,
    Import,
    Folder,
    Sample,
    Export,
    Exports,
    Quit,
    Undo,
    Redo,
    History,
    Brief,
    Brand,
    Script,
    Color,
    Settings,
    Simple,
    Pro,
    Toggle,
    Project,
    Activity,
    Agent,
    Left,
    Right,
    Reset,
    Modules,
    Minimize,
    Keys,
    Agents,
    About,
}
use Command::*;
const GROUPS: [(&str, &[Command]); 5] = [
    (
        "File",
        &[Open, Import, Folder, Sample, Export, Exports, Quit],
    ),
    ("Edit", &[Undo, Redo, History, Brief, Brand, Script]),
    ("View", &[Simple, Pro, Color, Settings, Toggle]),
    (
        "Window",
        &[
            Agent, Project, Activity, Left, Right, Reset, Modules, Minimize,
        ],
    ),
    ("Help", &[Keys, Agents, About]),
];
fn chord(key: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    if cfg!(target_os = "macos") {
        key.replace("Cmd+Shift+", "⇧⌘").replace("Cmd+", "⌘")
    } else {
        key.replace("Cmd+", "Ctrl+")
    }
}
impl Command {
    fn label(self) -> &'static str {
        match self {
            Open => "Open project…",
            Import => "Import files…",
            Folder => "Import folder…",
            Sample => "Try demo",
            Export => "Export…",
            Exports => "Show exports",
            Quit => "Quit Cutroom",
            Undo => "Undo edit",
            Redo => "Redo edit",
            History => "Edit history",
            Brief => "Edit brief",
            Brand => "Brand kit…",
            Script => "Edit script…",
            Color => "Light theme",
            Settings => "Appearance…",
            Simple => "Simple mode",
            Pro => "Pro mode",
            Toggle => "Show agent panel",
            Agent => "Agent",
            Project => "Project",
            Activity => "Activity",
            Left => "Dock agent left",
            Right => "Dock agent right",
            Reset => "Reset layout",
            Modules => "Manage modules…",
            Minimize => "Minimize",
            Keys => "Keyboard shortcuts",
            Agents => "Choose an agent…",
            About => "About Cutroom",
        }
    }
    fn binding(self) -> &'static str {
        match self {
            Open => "Cmd+Shift+O",
            Export => "Cmd+Shift+E",
            Quit => "Cmd+Q",
            Undo => "Cmd+Z",
            Redo => "Cmd+Shift+Z",
            Color => "Cmd+Shift+L",
            Settings => "Cmd+,",
            Toggle => "Cmd+Shift+A",
            Keys => "Cmd+/",
            Modules => "Cmd+Shift+M",
            Minimize => "Cmd+M",
            _ => "",
        }
    }
    fn disabled(self, s: &Studio) -> Option<&'static str> {
        if s.busy.is_some()
            && matches!(
                self,
                Open | Import
                    | Folder
                    | Sample
                    | Export
                    | Undo
                    | Redo
                    | Brief
                    | Quit
                    | Modules
                    | Agents
            )
        {
            return Some("Wait for the current task or stop it first.");
        }
        if s.project.is_none() && matches!(self, Undo | Redo | History | Brief | Brand | Script) {
            return Some("Open a project first.");
        }
        match self {
            Exports if s.report.is_none() => Some("Export a version to view the finished movies."),
            History if s.plans.is_empty() => Some("Create a version to see its history."),
            Undo | Redo if s.full_editor() => {
                Some("Use this editor’s Edit menu to undo or redo document changes.")
            }
            Undo | Redo if !s.can_restore(self == Redo) => {
                Some("Review an edited version to restore a change.")
            }
            _ => None,
        }
    }
    fn checked(self, s: &Studio) -> bool {
        match self {
            Color => s.t.light,
            Simple => !s.pro,
            Pro => s.pro,
            Toggle => s.side,
            Left => s.dock().edge(Tab::Agent) == Edge::Left,
            Right => s.dock().edge(Tab::Agent) == Edge::Right,
            _ => false,
        }
    }
}

impl Studio {
    pub fn set_mode(&mut self, pro: bool) {
        if pro == self.pro {
            return;
        }
        self.pro = pro;
        if !pro {
            self.live = false;
            self.use_quick_tools();
            self.switch(0);
        }
        self.preferences.layout(self.pro, self.side);
    }
    pub fn open_modules(&mut self) {
        self.store.selected = None;
        self.store.confirm = None;
        self.store.page = crate::modules::Page::Editors;
        self.store.message.clear();
        self.dialog = Some(Dialog::Store);
    }
    pub fn open_export(&mut self) {
        if !self.check_drafts(false) {
            return;
        }
        self.switch(0);
        if self.revised_brief() {
            self.step = 1;
        } else if self.approved {
            self.step = 4;
        } else {
            self.step = if self.project.is_none() {
                0
            } else if self.plans.is_empty() {
                1
            } else {
                2
            };
            self.status = "Approve the storyboard and render a preview to unlock export.".into();
        }
    }
    pub fn can_restore(&self, redo: bool) -> bool {
        self.busy.is_none()
            && self.uses_player()
            && self.approved
            && !self.revised_brief()
            && !self.workspace.has_draft(self.selected)
            && self.dialog.is_none()
            && self.review.revisions.get(self.selected).is_some_and(|r| {
                if redo {
                    r.redo.is_some()
                } else {
                    !r.changes.is_empty()
                }
            })
    }
    pub fn restore_edit(&mut self, redo: bool) {
        if self.can_restore(redo) {
            self.review_edit(crate::review::Edit::Restore(if redo {
                planner::review::Direction::Redo
            } else {
                planner::review::Direction::Undo
            }));
        }
    }
    fn perform(&mut self, cmd: Command) {
        if let Some(reason) = cmd.disabled(self) {
            self.status = reason.into();
            return;
        }
        match cmd {
            Open => self.dialog = Some(Dialog::Projects),
            Import => self.bus.pick(Picker::Files),
            Folder => self.bus.pick(Picker::Folder),
            Sample => self.import(vec![project::demo()]),
            Export => self.open_export(),
            Exports => self.show_exports(),
            Quit => {
                if self.check_drafts(true) {
                    self.protect_documents(Transition::Quit);
                }
            }
            Undo | Redo => self.restore_edit(cmd == Redo),
            History => self.dialog = Some(Dialog::History),
            Brief => {
                self.switch(0);
                self.step = 1;
            }
            Brand => self.dialog = Some(Dialog::Brand),
            Script => self.dialog = Some(Dialog::Script),
            Color => self.change_appearance(Appearance {
                light: !self.t.light,
                ..self.t.appearance()
            }),
            Settings => self.dialog = Some(Dialog::Appearance),
            Simple | Pro => self.set_mode(cmd == Pro),
            Toggle => self.show_panel(!self.side),
            Agent => self.show_tab(Tab::Agent),
            Project => self.show_tab(Tab::Project),
            Activity => self.show_tab(Tab::Activity),
            Left => self.move_tab(Tab::Agent, Edge::Left),
            Right => self.move_tab(Tab::Agent, Edge::Right),
            Reset => self.reset_dock(),
            Modules => self.open_modules(),
            Minimize => self
                .bus
                .ctx
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            Keys => self.dialog = Some(Dialog::Shortcuts),
            Agents => self.dialog = Some(Dialog::Agents),
            About => self.dialog = Some(Dialog::About),
        }
    }
    pub fn command_shortcuts(&mut self, ctx: &Context) -> bool {
        if egui::Popup::is_any_open(ctx) {
            return false;
        }
        for (key, shift, cmd) in [
            (Key::Slash, false, Keys),
            (Key::O, true, Open),
            (Key::E, true, Export),
            (Key::M, true, Modules),
            (Key::A, true, Toggle),
        ] {
            if shortcut(ctx, key, shift) {
                self.perform(cmd);
                return true;
            }
        }
        false
    }

    pub fn application_menu(&mut self, ui: &mut Ui, compact: bool) {
        let t = self.t;
        let response = named_button(
            ui,
            t,
            if compact { "" } else { "Menu" },
            Some(Icon::Menu),
            Kind::Ghost,
            "Menu",
        )
        .on_hover_text("File, Edit, View, Window and Help");
        let id = response.id.with("selection");
        if response.clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(id, (0usize, 0usize)));
        }
        let mut selection = ui
            .ctx()
            .data(|d| d.get_temp::<(usize, usize)>(id))
            .unwrap_or_default();
        let mut chosen = None;
        Popup::from_toggle_button_response(&response)
            .align(egui::RectAlign::BOTTOM_START)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .gap(6.)
            .layout(Layout::top_down(Align::Min))
            .width(344.)
            .show(|ui| {
                ui.set_width(344.);
                let (group, row) = &mut selection;
                let pressed = |k| {
                    ui.ctx()
                        .input_mut(|i| i.consume_key(egui::Modifiers::NONE, k))
                };
                if pressed(Key::ArrowLeft) {
                    *group = (*group + 4) % 5;
                    *row = 0;
                }
                if pressed(Key::ArrowRight) {
                    *group = (*group + 1) % 5;
                    *row = 0;
                }
                let count = GROUPS[*group].1.len();
                if pressed(Key::ArrowUp) {
                    *row = (*row + count - 1) % count;
                }
                if pressed(Key::ArrowDown) {
                    *row = (*row + 1) % count;
                }
                let enter = pressed(Key::Enter);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    for (i, (name, _)) in GROUPS.iter().enumerate() {
                        if choice(ui, t, name, i == *group) {
                            *group = i;
                            *row = 0;
                        }
                    }
                });
                line(ui, t);
                ui.spacing_mut().item_spacing.y = 0.;
                for (i, &cmd) in GROUPS[*group].1.iter().enumerate() {
                    let reason = cmd.disabled(self);
                    let enabled = reason.is_none();
                    let (rect, res) = ui
                        .allocate_exact_size(vec2(ui.available_width(), 28.), egui::Sense::click());
                    res.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, enabled, cmd.label())
                    });
                    if res.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                        *row = i;
                    }
                    if i == *row || res.has_focus() {
                        ui.painter().rect_filled(rect, 4, t.selected);
                    }
                    let color = if enabled { t.text } else { t.disabled };
                    let p = ui.painter();
                    if cmd.checked(self) {
                        icon(
                            p,
                            rect.left_center() + vec2(12., 0.),
                            14.,
                            Icon::Check,
                            t.accent,
                        );
                    }
                    p.text(
                        rect.left_center() + vec2(28., 0.),
                        egui::Align2::LEFT_CENTER,
                        cmd.label(),
                        regular(13.),
                        color,
                    );
                    p.text(
                        rect.right_center() - vec2(8., 0.),
                        egui::Align2::RIGHT_CENTER,
                        chord(cmd.binding()),
                        regular(12.),
                        if enabled { t.dim } else { t.disabled },
                    );
                    if let Some(reason) = reason {
                        res.on_hover_text(reason);
                    } else if res.clicked() || (enter && i == *row) {
                        chosen = Some(cmd);
                        ui.close();
                    }
                }
            });
        ui.ctx().data_mut(|d| d.insert_temp(id, selection));
        if let Some(cmd) = chosen {
            self.perform(cmd);
        }
    }
    pub fn shortcuts_dialog(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.label(label(
            "Workspace shortcuts follow the tools shown in the toolbar.",
            13.,
            t.muted,
        ));
        let row = |ui: &mut Ui, label_text: &str, key: &str| {
            ui.horizontal(|ui| {
                ui.label(label(label_text, 13., t.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(heading(chord(key), 12., t.muted));
                });
            });
        };
        ui.spacing_mut().item_spacing.x = 28.;
        ui.columns(2, |columns| {
            for (i, &(name, commands)) in GROUPS.iter().enumerate() {
                let ui = &mut columns[usize::from(i == 3 || i == 4)];
                ui.add_space(8.);
                ui.label(heading(name, 12., t.accent));
                line(ui, t);
                for &cmd in commands {
                    if !cmd.binding().is_empty() {
                        row(ui, cmd.label(), cmd.binding());
                    }
                }
                if name == "View" {
                    row(ui, "Play or pause preview", "Space");
                }
                if name == "Window" {
                    for (i, &n) in self.available.iter().enumerate() {
                        row(ui, PERSONAS[n], &format!("Cmd+{}", i + 1));
                    }
                }
            }
        });
        ui.add_space(8.);
        line(ui, t);
        ui.label(label("In an editor, use its own menus for document shortcuts. Escape dismisses a menu or dialog.",12.,t.dim));
        if action(ui, t, "Done") {
            self.dialog = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_command_is_named_and_shortcuts_are_unique() {
        let mut keys = std::collections::HashSet::new();
        for (_, commands) in GROUPS {
            for &cmd in commands {
                assert!(!cmd.label().is_empty());
                if !cmd.binding().is_empty() {
                    assert!(keys.insert(chord(cmd.binding())));
                }
            }
        }
        assert!(keys.len() >= 10);
    }
}
