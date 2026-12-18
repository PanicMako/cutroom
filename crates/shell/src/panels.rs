//! The shell owns its tool panels. Native editors retain their own docks.
//! A tab belongs to exactly one edge of one workspace, even while hidden.
use crate::{
    app::{Dialog, Studio},
    worker::Picker,
};
use egui::{
    Align, Align2, CursorIcon, Frame, Id, Layout, Margin, Panel, Rect, Role, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use serde::{Deserialize, Serialize};
use ui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Left,
    Right,
}
impl Edge {
    pub fn other(self) -> Self {
        if self == Self::Left {
            Self::Right
        } else {
            Self::Left
        }
    }
    fn title(self) -> &'static str {
        if self == Self::Left {
            "Dock left"
        } else {
            "Dock right"
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    Agent,
    Project,
    Activity,
}
impl Tab {
    pub const ALL: [Self; 3] = [Self::Agent, Self::Project, Self::Activity];
    pub fn name(self) -> &'static str {
        match self {
            Self::Agent => "Agent",
            Self::Project => "Project",
            Self::Activity => "Activity",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Agent => Icon::Agent,
            Self::Project => Icon::Folder,
            Self::Activity => Icon::History,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub width: u16,
    pub tab: Tab,
    pub open: bool,
}
impl Default for Group {
    fn default() -> Self {
        Self {
            tab: Tab::Agent,
            open: true,
            width: 288,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    edges: [Edge; 3],
    groups: [Group; 2],
    preferred: Edge,
}
impl Default for Dock {
    fn default() -> Self {
        Self {
            edges: [Edge::Right; 3],
            groups: [
                Group {
                    open: false,
                    ..Default::default()
                },
                Group::default(),
            ],
            preferred: Edge::Right,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Docks(pub [Dock; 7]);
impl Docks {
    pub fn migrated(hidden: bool) -> Self {
        let mut docks = Self::default();
        for d in &mut docks.0 {
            d.show(Tab::Agent, !hidden);
        }
        docks
    }
}
impl Dock {
    pub fn edge(self, t: Tab) -> Edge {
        self.edges[t as usize]
    }
    fn tabs(self, e: Edge) -> impl Iterator<Item = Tab> {
        Tab::ALL.into_iter().filter(move |&t| self.edge(t) == e)
    }
    pub fn group(self, e: Edge) -> Option<Group> {
        let mut group = self.groups[e as usize];
        if self.edge(group.tab) != e {
            group.tab = self.tabs(e).next()?;
        }
        group.width = group.width.clamp(232, 480);
        Some(group)
    }
    pub fn visible(self, t: Tab) -> bool {
        self.group(self.edge(t)).is_some_and(|g| g.open)
    }
    fn show(&mut self, t: Tab, open: bool) {
        let e = self.edge(t);
        self.groups[e as usize].open = open;
        if open {
            self.preferred = e;
            self.groups[e as usize].tab = t;
        }
    }
    fn dock(&mut self, t: Tab, dest: Edge) {
        self.edges[t as usize] = dest;
        self.show(t, true);
        let from = dest.other();
        self.groups[from as usize] = self.group(from).unwrap_or(Group {
            open: false,
            ..Default::default()
        });
    }
    fn bounds(self, edge: Edge, available: f32) -> (bool, f32) {
        let split = self.group(edge.other()).is_some_and(|g| g.open);
        // At minimum width, keep the selected group and automatically restore
        // its neighbour when there is room again. Persist neither clamp.
        let both = split && available >= 1136.;
        let max = if both {
            ((available - 656.) * 0.5).clamp(232., 480.)
        } else {
            (available - 648.).clamp(232., 480.)
        };
        (!split || both || edge == self.preferred, max)
    }
    /// The content area of this persona after any panel animation settles.
    /// Use the same width limits as the live panels, including compact mode.
    pub fn editor_rect(self, mut viewport: Rect) -> Rect {
        viewport.min.y += TOP_BAR + CONTEXT_BAR;
        viewport.max.y -= STATUS_BAR;
        let available = viewport.width();
        for edge in [Edge::Left, Edge::Right] {
            let (space, max) = self.bounds(edge, available);
            if let Some(group) = self.group(edge)
                && space
                && group.open
            {
                let width = f32::from(group.width).min(max);
                match edge {
                    Edge::Left => viewport.min.x += width,
                    Edge::Right => viewport.max.x -= width,
                }
            }
        }
        viewport
    }
}

impl Studio {
    pub fn dock(&self) -> Dock {
        self.docks.0[self.persona]
    }
    fn persist_dock(&mut self, value: Dock) {
        self.side = value.visible(Tab::Agent);
        if value != self.dock() {
            self.docks.0[self.persona] = value;
            self.preferences.docks(self.docks);
            self.preferences.layout(self.pro, self.side);
        }
    }
    pub fn reset_dock(&mut self) {
        self.persist_dock(Dock::default());
    }
    pub fn show_tab(&mut self, t: Tab) {
        let mut d = self.dock();
        d.show(t, true);
        self.persist_dock(d);
    }
    pub fn show_panel(&mut self, visible: bool) {
        let mut d = self.dock();
        d.show(Tab::Agent, visible);
        self.persist_dock(d);
    }
    pub fn show_all_panels(&mut self, visible: bool) {
        for d in &mut self.docks.0 {
            d.show(Tab::Agent, visible);
        }
        self.side = visible;
        self.preferences.docks(self.docks);
        self.preferences.layout(self.pro, self.side);
    }
    pub fn move_tab(&mut self, t: Tab, edge: Edge) {
        let mut d = self.dock();
        d.dock(t, edge);
        self.persist_dock(d);
    }
    pub fn docked_panels(&mut self, ui: &mut Ui) {
        let available = ui.available_width();
        let workspace = ui.available_rect_before_wrap();
        let persona = self.persona;
        let dock = self.dock();
        for edge in [Edge::Left, Edge::Right] {
            let Some(group) = dock.group(edge) else {
                continue;
            };
            let (space, max) = dock.bounds(edge, available);
            let enabled = space && group.open;
            let id = Id::unique(("workspace panels", persona, edge as u8));
            let k = if self.t.reduced_motion {
                f32::from(enabled)
            } else {
                ui.ctx().animate_bool_with_time_and_easing(
                    id.with("visible"),
                    enabled,
                    PANEL_TIME,
                    |s| s * s * (3. - 2. * s),
                )
            };
            if k <= 0. {
                continue;
            }
            let width = f32::from(group.width).min(max);
            let left = edge == Edge::Left;
            let panel = if left {
                Panel::left(id)
            } else {
                Panel::right(id)
            };
            let t = self.t;
            let resp = panel
                .show_separator_line(false)
                .resizable(false)
                .exact_size(width * k)
                .frame(Frame::NONE.fill(t.panel))
                .show(ui, |ui| {
                    let shown = ui.max_rect();
                    let mut rect = shown;
                    if left {
                        rect.min.x = rect.max.x - width;
                    } else {
                        rect.max.x = rect.min.x + width;
                    }
                    let mut inner = ui.new_child(
                        UiBuilder::new()
                            .id_salt(id)
                            .max_rect(rect)
                            .layout(Layout::top_down(Align::Min)),
                    );
                    inner.set_clip_rect(shown.intersect(ui.clip_rect()));
                    if !enabled {
                        inner.disable();
                    }
                    if self.store.first_run && edge == dock.edge(Tab::Agent) {
                        Frame::NONE
                            .inner_margin(12)
                            .show(&mut inner, |ui| self.tool_offer(ui));
                    } else {
                        self.panel_tabs(&mut inner, edge, group.tab, workspace);
                        Frame::NONE.inner_margin(Margin::same(12)).show(
                            &mut inner,
                            |ui| match group.tab {
                                Tab::Agent => self.assistant(ui),
                                Tab::Project => self.project_panel(ui),
                                Tab::Activity => self.activity_panel(ui),
                            },
                        );
                    }
                });
            let frame = resp.response.rect;
            let x = if left { frame.right() } else { frame.left() };
            let handle =
                Rect::from_center_size(pos2(x, frame.center().y), vec2(6., frame.height()));
            let grip = ui
                .interact(handle, id.with("resize"), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            let hot = grip.hovered() || grip.dragged();
            ui.painter().vline(
                x,
                frame.y_range(),
                if hot {
                    Stroke::new(2., t.accent)
                } else {
                    t.divider(ui)
                },
            );
            if grip.dragged()
                && let Some(p) = grip.interact_pointer_pos()
            {
                let next = if left {
                    p.x - frame.left()
                } else {
                    frame.right() - p.x
                };
                self.docks.0[persona].groups[edge as usize].width =
                    next.round().clamp(232., max) as u16;
            }
            if grip.drag_stopped() {
                self.preferences.docks(self.docks);
            }
        }
    }
    fn panel_tabs(&mut self, ui: &mut Ui, edge: Edge, current: Tab, workspace: Rect) {
        let d = self.dock();
        let t = self.t;
        let width = ui.available_width();
        let (header, _) = ui.allocate_exact_size(vec2(width, PANEL_TABS), Sense::hover());
        ui.painter().rect_filled(header, 0, t.rail);
        ui.painter()
            .hline(header.x_range(), header.bottom(), t.divider(ui));
        let tabs: Vec<_> = d.tabs(edge).collect();
        let narrow = width < 256. && tabs.len() == 3;
        let mut x = header.left() + 4.;
        let y = header.center().y;
        for tab in tabs {
            let active = current == tab;
            let named = !narrow || active;
            let label = tab.name();
            let size = if named {
                ui.painter()
                    .layout_no_wrap(label.into(), bold(12.), t.text)
                    .size()
                    .x
                    .ceil()
                    + 16.
            } else {
                32.
            };
            let area = Rect::from_min_size(pos2(x, header.top()), vec2(size, PANEL_TABS));
            let response = ui
                .interact(
                    area,
                    ui.scope_id().with(("tab", tab as usize)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, active, label));
            if active || response.hovered() {
                ui.painter()
                    .rect_filled(area, 0, if active { t.panel } else { t.hover });
            }
            let fg = if active || response.hovered() {
                t.text
            } else {
                t.muted
            };
            if active {
                ui.painter().hline(
                    x + 8. ..=area.right() - 8.,
                    area.bottom() - 1.,
                    Stroke::new(2., t.accent),
                );
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    area.shrink(1.),
                    3,
                    Stroke::new(2., t.accent),
                    StrokeKind::Inside,
                );
            }
            if named {
                ui.painter()
                    .text(area.center(), Align2::CENTER_CENTER, label, bold(12.), fg);
            } else {
                icon(ui.painter(), area.center(), 16., tab.icon(), fg);
            }
            if response.double_clicked() {
                let mut next = d;
                next.show(tab, false);
                self.persist_dock(next);
            } else if response.clicked() {
                self.show_tab(tab);
            }
            if (response.dragged() || response.drag_stopped())
                && let Some(p) = ui.ctx().pointer_latest_pos()
            {
                let dest = if p.x < workspace.center().x {
                    Edge::Left
                } else {
                    Edge::Right
                };
                let mut preview = workspace;
                if dest == Edge::Left {
                    preview.max.x = workspace.left() + 232.;
                } else {
                    preview.min.x = workspace.right() - 232.;
                }
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    Id::unique("dock target"),
                ));
                painter.rect(
                    preview,
                    0,
                    t.accent.gamma_multiply(0.15),
                    Stroke::new(2., t.accent),
                    StrokeKind::Inside,
                );
                let badge = Rect::from_center_size(preview.center(), vec2(116., 32.));
                painter.rect_filled(badge, 5, t.accent);
                painter.text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    dest.title(),
                    bold(12.),
                    t.ink,
                );
                if response.drag_stopped() && workspace.contains(p) {
                    self.move_tab(tab, dest);
                }
            }
            response.on_hover_text(format!("{label} · Drag to dock, double-click to collapse"));
            x += size;
        }
        let mut end = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_center_size(
                    pos2(header.right() - 30., y),
                    vec2(56., PANEL_TABS),
                ))
                .layout(Layout::right_to_left(Align::Center)),
        );
        end.spacing_mut().item_spacing.x = 0.;
        if glyph(&mut end, t, Icon::Close, "Collapse panel") {
            let mut next = d;
            next.show(current, false);
            self.persist_dock(next);
        }
        let menu = named_button(
            &mut end,
            t,
            "",
            Some(Icon::More),
            Kind::Ghost,
            "Panel options",
        )
        .on_hover_text("Panel options");
        egui::Popup::from_toggle_button_response(&menu)
            .layout(Layout::top_down(Align::Min))
            .show(|ui| {
                if ui.button(edge.other().title()).clicked() {
                    self.move_tab(current, edge.other());
                    ui.close();
                }
                if ui.button("Reset layout").clicked() {
                    self.reset_dock();
                    ui.close();
                }
            });
    }

    fn project_panel(&mut self, ui: &mut Ui) {
        let t = self.t;
        ScrollArea::vertical()
            .id_salt("project navigator")
            .show(ui, |ui| {
                ui.label(heading("Project files", 14., t.text));
                if let Some(p) = &self.project {
                    let root = p.root.clone();
                    ui.add(egui::Label::new(label(&p.settings.name, 13., t.text)).truncate())
                        .on_hover_text(root.display().to_string());
                    ui.label(label(
                        format!(
                            "{} sources   ·   {} versions",
                            self.lib.media.len(),
                            self.plans.len()
                        ),
                        12.,
                        t.dim,
                    ));
                    if ghost(ui, t, "Show project folder") {
                        self.reveal(root);
                    }
                    line(ui, t);
                    ui.label(heading("Jump to", 12., t.text));
                    for (i, title) in STEPS.iter().enumerate() {
                        if ui
                            .add_enabled(
                                self.can_step(i),
                                egui::Button::selectable(
                                    self.persona == 0 && self.step == i,
                                    *title,
                                ),
                            )
                            .clicked()
                        {
                            self.switch(0);
                            self.step = i;
                        }
                    }
                    if !self.plans.is_empty() {
                        line(ui, t);
                        ui.label(heading("Versions", 12., t.text));
                        for i in 0..self.plans.len() {
                            let plan = &self.plans[i];
                            let title = format!(
                                "{}   {}   ·   {}",
                                plan.id.to_uppercase(),
                                plan.strategy.title(),
                                duration(plan.duration())
                            );
                            if choice(ui, t, &title, self.selected == i) {
                                self.switch(0);
                                self.selected = i;
                                self.step = if self.can_step(3) {
                                    3
                                } else if self.can_step(2) {
                                    2
                                } else {
                                    1
                                };
                                self.player.reset();
                            }
                        }
                    }
                } else {
                    ui.label(label(
                        "Add files to start a new project, or open an existing edit.",
                        13.,
                        t.muted,
                    ));
                    if action(ui, t, "Add files") {
                        self.bus.pick(Picker::Files);
                    }
                }
                line(ui, t);
                if ghost(ui, t, "Open a project") {
                    self.dialog = Some(Dialog::Projects);
                }
                if ghost(ui, t, "Choose project folder") {
                    self.bus.pick(Picker::Destination);
                }
            });
    }
    fn activity_panel(&mut self, ui: &mut Ui) {
        let t = self.t;
        ui.horizontal(|ui| {
            ui.label(heading("Project activity", 14., t.text));
            if !self.plans.is_empty() && ghost(ui, t, "Edit history") {
                self.dialog = Some(Dialog::History);
            }
        });
        line(ui, t);
        ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            if self.notes.is_empty() {
                ui.label(label(
                    "Imports, edits and exports will appear here.",
                    13.,
                    t.dim,
                ));
            }
            for (i, note) in self.notes.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{:02}", i + 1))
                            .monospace()
                            .size(11.)
                            .color(t.dim),
                    );
                    ui.add(egui::Label::new(label(note, 12., t.muted)).wrap());
                });
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn warm_editor_bounds_match_each_personas_settled_panels() {
        let mut dock = Dock::default();
        let viewport = Rect::from_min_size(pos2(5., 7.), vec2(1300., 820.));
        assert_eq!(
            dock.editor_rect(viewport),
            Rect::from_min_size(pos2(5., 87.), vec2(1012., 716.))
        );
        dock.show(Tab::Agent, false);
        assert_eq!(dock.editor_rect(viewport).size(), vec2(1300., 716.));
        dock.show(Tab::Agent, true);
        dock.dock(Tab::Project, Edge::Left);
        dock.groups[0].width = 470;
        let wide = dock.editor_rect(viewport);
        assert_eq!(wide.left(), 327.);
        assert_eq!(wide.width(), 690.);
        let narrow = Rect::from_min_size(viewport.min, vec2(980., 660.));
        // Only the preferred panel fits. The inactive group retains its size.
        assert_eq!(dock.editor_rect(narrow).left(), 337.);
        assert_eq!(dock.editor_rect(narrow).size(), vec2(648., 556.));
        assert_eq!(dock.editor_rect(viewport), wide);
        assert_eq!(dock.groups[0].width, 470);
    }

    #[test]
    fn moving_a_panel_keeps_one_owner_and_restores_both_groups_when_space_returns() {
        let mut all = Docks::default();
        let d = &mut all.0[2];
        d.dock(Tab::Agent, Edge::Left);
        assert_eq!(d.group(Edge::Left).unwrap().tab, Tab::Agent);
        assert_eq!(d.group(Edge::Right).unwrap().tab, Tab::Project);
        assert!(!d.bounds(Edge::Right, 980.).0);
        assert!(d.bounds(Edge::Right, 1440.).0);
        d.groups[0].width = 410;
        d.show(Tab::Activity, false);
        let reloaded: Docks = serde_json::from_str(&serde_json::to_string(&all).unwrap()).unwrap();
        assert_eq!(reloaded, all);
        assert_eq!(reloaded.0[1], Dock::default());
        assert!(!reloaded.0[2].visible(Tab::Project));
        assert!(reloaded.0[2].visible(Tab::Agent));
        assert_eq!(reloaded.0[2].group(Edge::Left).unwrap().width, 410);
        for tab in Tab::ALL {
            assert_eq!(
                [Edge::Left, Edge::Right]
                    .into_iter()
                    .flat_map(|e| reloaded.0[2].tabs(e))
                    .filter(|t| *t == tab)
                    .count(),
                1
            );
        }
    }
}
