//! Shell-only tools. Full editor workspaces keep their own native toolbars.
use super::{inspector::VideoTool, *};
use egui::{Key, Role, UiBuilder, WidgetInfo};

pub(super) struct Rail {
    ui: Ui,
    t: Palette,
}
impl Rail {
    pub(super) fn new(ui: &mut Ui, t: Palette, rect: &mut Rect) -> Self {
        let r = Rect::from_min_size(rect.min, vec2(40., rect.height()));
        rect.min.x += 44.;
        ui.painter().rect_filled(r, 0, t.panel);
        let mut ui = ui.new_child(
            UiBuilder::new()
                .id_salt("tools")
                .max_rect(r.shrink(4.))
                .layout(Layout::top_down(Align::Min)),
        );
        ui.spacing_mut().item_spacing.y = 4.;
        Self { ui, t }
    }
    pub(super) fn group(&mut self) {
        self.ui.add_space(4.);
        line(&mut self.ui, self.t);
        self.ui.add_space(4.);
    }
    pub(super) fn tool(
        &mut self,
        what: Icon,
        title: &str,
        on: Option<bool>,
        disabled: Option<&str>,
    ) -> bool {
        let ui = &mut self.ui;
        let t = self.t;
        let enabled = disabled.is_none() && ui.is_enabled();
        let (r, response) = ui.allocate_exact_size(vec2(32., 32.), Sense::click());
        response.widget_info(|| match on {
            Some(pressed) => WidgetInfo::selected(Role::Button, enabled, pressed, title),
            None => WidgetInfo::labeled(Role::Button, enabled, title),
        });
        let active = on == Some(true);
        let p = ui.painter();
        let blend = t.hover_amount(&response);
        if enabled && (active || blend > 0. || response.is_pointer_button_down_on()) {
            let bg = if response.is_pointer_button_down_on() {
                t.pressed
            } else if active {
                t.selected
            } else {
                t.panel.lerp_to_gamma(t.hover, blend)
            };
            p.rect_filled(r, 4, bg);
        }
        if active {
            p.vline(
                r.left() + 1.,
                r.top() + 5. ..=r.bottom() - 5.,
                Stroke::new(2., t.accent),
            );
        }
        if enabled && response.has_focus() {
            p.rect_stroke(r, 4, Stroke::new(2., t.accent), StrokeKind::Inside);
        }
        icon(
            p,
            r.center(),
            18.,
            what,
            if !enabled {
                t.disabled
            } else if active {
                t.accent
            } else {
                t.muted
            },
        );
        if let Some(reason) = disabled {
            response.on_hover_text(format!("{title}\n{reason}"));
            false
        } else {
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(title)
                .clicked()
        }
    }
}

impl Studio {
    pub(super) fn cut_rail(&mut self, ui: &mut Ui, rect: &mut Rect, draft: &Draft, index: usize) {
        let plan = &draft.working;
        let mut rail = Rail::new(ui, self.t, rect);
        let keys = !ui.ctx().egui_wants_keyboard_input()
            && self.dialog.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|i| i.modifiers.is_none());
        let pressed = |k| keys && ui.input(|i| i.key_pressed(k));
        let wait = self
            .busy
            .is_some()
            .then_some("Finish the current task first.");
        match self.persona {
            1 => {
                for (tool, symbol, title, key) in [
                    (
                        VideoTool::Scene,
                        Icon::Select,
                        "Edit scene and captions  ·  V",
                        Key::V,
                    ),
                    (
                        VideoTool::Picture,
                        Icon::Crop,
                        "Frame picture  ·  F",
                        Key::F,
                    ),
                    (VideoTool::Trim, Icon::Cut, "Trim at playhead  ·  T", Key::T),
                ] {
                    if rail.tool(symbol, title, Some(self.workspace.video_tool == tool), None)
                        || pressed(key)
                    {
                        self.workspace.video_tool = tool;
                    }
                }
            }
            2 => {
                if rail.tool(Icon::Type, "Find opening title", None, wait) {
                    self.quick_action(2, 1);
                }
                if rail.tool(Icon::Layers, "Jump to next graphic", None, wait) {
                    self.quick_action(2, 0);
                }
            }
            3 => {
                let saved = self.cover_texture(self.editors.cover).is_some();
                let showing = saved && self.workspace.covers.show_saved;
                if rail.tool(Icon::Scan, "Pick frame", Some(!showing), None) {
                    self.workspace.covers.show_saved = false;
                    self.player.playing = false;
                }
                if rail.tool(
                    Icon::Photo,
                    "Inspect saved cover",
                    Some(showing),
                    (!saved).then_some("Save a cover first."),
                ) {
                    self.workspace.covers.show_saved = true;
                    self.player.playing = false;
                }
            }
            4 => {
                if rail.tool(
                    Icon::Volume,
                    "Check levels",
                    None,
                    wait.or((!self.approved).then_some("Approve the preview first.")),
                ) {
                    self.check_levels();
                }
                if rail.tool(
                    Icon::Sound,
                    "Mute preview audio",
                    Some(self.player.muted),
                    None,
                ) {
                    self.player.muted = !self.player.muted;
                }
            }
            _ => {}
        }
        rail.group();
        for (symbol, key, label, next) in [
            (
                Icon::Left,
                Key::OpenBracket,
                "Previous scene  ·  [",
                index.checked_sub(1),
            ),
            (
                Icon::Right,
                Key::CloseBracket,
                "Next scene  ·  ]",
                (index + 1 < plan.beats.len()).then_some(index + 1),
            ),
        ] {
            if (rail.tool(
                symbol,
                label,
                None,
                next.is_none().then_some("End of the timeline."),
            ) || pressed(key))
                && let Some((at, _)) = next.and_then(|n| plan.timeline().nth(n))
            {
                self.workspace.covers.show_saved = false;
                self.player.playing = false;
                self.player.seek(at);
            }
        }
        rail.group();
        if rail.tool(Icon::History, "View edit history", None, wait) {
            self.dialog = Some(Dialog::History);
        }
        if rail.tool(
            Icon::Comment,
            "Review this moment",
            None,
            wait.or((!self.approved).then_some("Approve the preview first.")),
        ) {
            if *plan != draft.original {
                self.dialog = Some(Dialog::Pending(Pending::Cut {
                    version: self.selected,
                    tab: draft.tab,
                }));
            } else if self.check_drafts(false) {
                self.switch(0);
                self.step = 3;
            }
        }
    }
}
