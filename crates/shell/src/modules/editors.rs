//! Keep the installed copy, signed offer and primary controls on one line.
use super::{transfer::size, *};
use egui::{Role, Sense, Stroke, StrokeKind, WidgetInfo};
use ui_kit::{Kind, button};

const EDITOR: f32 = 160.;
const INSTALLED: f32 = 148.;
const OFFER: f32 = 135.;

fn row_height(ui: &Ui) -> f32 {
    if ui.ctx().content_rect().height() < 730. {
        42.
    } else {
        52.
    }
}

fn column(ui: &mut Ui, width: f32, content: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.add_space((row_height(ui) - 34.) / 2.);
        ui.spacing_mut().item_spacing.y = 2.;
        content(ui);
    });
}

fn power(ui: &mut Ui, t: Palette, row: &Installed) -> bool {
    let on = row.enabled;
    let verb = if on { "Disable" } else { "Enable" };
    let name = format!("{verb} {:?}", row.app);
    let (r, _) = ui.allocate_exact_size(vec2(38., 28.), Sense::hover());
    let response = ui.interact(r, super::power_id(row.app), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), on, &name));
    let rail = Rect::from_center_size(r.center(), vec2(34., 18.));
    let knob = if t.reduced_motion {
        f32::from(on)
    } else {
        ui.ctx().animate_bool_with_time(response.id, on, 0.12)
    };
    let color = if on { t.accent } else { t.rail_edge };
    let hover = t.hover_amount(&response);
    let painter = ui.painter();
    painter.rect_filled(rail, 9, color.lerp_to_gamma(t.text, 0.12 * hover));
    painter.circle_filled(
        rail.center() + vec2((knob - 0.5) * 16., 0.),
        6.,
        if on { t.ink } else { t.text },
    );
    if response.has_focus() {
        painter.rect_stroke(
            rail.expand(2.),
            11,
            Stroke::new(2., t.accent),
            StrokeKind::Outside,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{name} without deleting files"))
        .clicked()
}

impl Studio {
    pub(super) fn editors_page(&mut self, ui: &mut Ui) {
        let t = self.t;
        if self.store.ready {
            self.store.updates.ensure_catalog(&self.bus);
        }
        ui.horizontal(|ui| {
            ui.add_space(34. + ui.spacing().item_spacing.x);
            for (title, width) in [
                ("Editor", EDITOR),
                ("Installed", INSTALLED),
                ("Latest", OFFER),
            ] {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(5.);
                    ui.label(label(title, 12., t.muted));
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.store.updates.checking() {
                    ui.spinner();
                } else if ui
                    .add_enabled_ui(!self.store.updates.busy(), |ui| ghost(ui, t, "Refresh"))
                    .inner
                {
                    self.store.updates.check(&self.bus);
                }
            });
        });
        line(ui, t);
        let height = (ui.ctx().content_rect().height() - 266.).clamp(238., 510.);
        ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, true])
            .id_salt("editor-list")
            .show(ui, |ui| {
                for row in self.store.rows.clone() {
                    let n = tab(row.app);
                    let expanded = self.store.selected == Some(row.app);
                    let offer = self
                        .store
                        .updates
                        .verified
                        .as_ref()
                        .and_then(|r| r.offers.iter().find(|o| o.app == row.app))
                        .cloned();
                    let newer = offer
                        .as_ref()
                        .is_some_and(|o| row.version.as_ref().is_some_and(|v| *v < o.version));
                    let included = row.included_version.as_ref().filter(|v| {
                        (row.bundled || (row.version.is_none() && row.last_used.as_ref() == Some(*v)))
                            && offer.as_ref().is_none_or(|o| o.version <= **v)
                    });
                    let available = included.is_some() || offer.is_some();
                    ui.push_id(row.app.id(), |ui| {
                        ui.horizontal(|ui| {
                            ui.set_min_height(row_height(ui));
                            editor_icon(ui, t, n, 34.);
                            column(ui, EDITOR, |ui| {
                                ui.label(heading(PERSONAS[n], 14., t.text));
                                let note = if row.repair {
                                    "Needs repair"
                                } else if row.version.is_some() {
                                    if !row.enabled {
                                        "Disabled"
                                    } else if row.bundled {
                                        "Included"
                                    } else {
                                        "Installed"
                                    }
                                } else if row.last_used.is_some() {
                                    "Removed"
                                } else if n <= 2 {
                                    "Default editor"
                                } else if n <= 4 {
                                    "Recommended"
                                } else {
                                    "Optional"
                                };
                                ui.label(label(
                                    note,
                                    12.,
                                    if row.repair { t.warning } else { t.muted },
                                ));
                            });
                            column(ui, INSTALLED, |ui| {
                                if let Some(version) = &row.version {
                                    ui.label(label(version.to_string(), 12., t.text));
                                    ui.label(label(size(row.installed_bytes), 12., t.muted));
                                } else {
                                    ui.label(label("—", 12., t.muted));
                                    ui.label(label(purpose(n), 12., t.muted));
                                }
                            });
                            column(ui, OFFER, |ui| {
                                if let Some(v) = included {
                                    ui.label(label(v.to_string(), 12., t.text));
                                    ui.label(label("Included build", 12., t.muted));
                                } else if let Some(o) = &offer {
                                    ui.label(label(
                                        o.version.to_string(),
                                        12.,
                                        if newer { t.strong } else { t.text },
                                    ));
                                    ui.label(label(
                                        format!(
                                            "{} {}",
                                            size(o.bytes),
                                            if self.store.updates.offline {
                                                "archive"
                                            } else {
                                                "download"
                                            }
                                        ),
                                        12.,
                                        t.muted,
                                    ));
                                } else {
                                    ui.label(label(
                                        if self.store.updates.checking() {
                                            "Checking…"
                                        } else {
                                            "Unavailable"
                                        },
                                        12.,
                                        t.muted,
                                    ));
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.busy.is_some() {
                                    ui.disable();
                                }
                                if row.version.is_none() && !row.repair {
                                    let op = row.actions()[0].clone();
                                    let clicked = ui.add_enabled_ui(available, |ui| {
                                        button(ui, t, op.label(), None, Kind::Chip)
                                            .on_disabled_hover_text("Refresh to check for a compatible build.")
                                            .clicked()
                                    }).inner;
                                    if clicked {
                                        self.request_change(row.app, op);
                                    }
                                    return;
                                }
                                let manage = ui.allocate_ui_with_layout(
                                    vec2(65., 28.),
                                    Layout::right_to_left(Align::Center),
                                    |ui| {
                                        ui.set_width(65.);
                                        choice(
                                            ui,
                                            t,
                                            if expanded { "Less" } else { "Manage" },
                                            expanded,
                                        )
                                    },
                                );
                                if manage.inner {
                                    self.store.selected = (!expanded).then_some(row.app);
                                    self.store.message.clear();
                                }
                                if row.repair {
                                    if !expanded && available && ghost(ui, t, "Reinstall") {
                                        self.request_change(row.app, Action::Reinstall);
                                    }
                                } else {
                                    if power(ui, t, &row) {
                                        self.request_change(
                                            row.app,
                                            if row.enabled {
                                                Action::Disable
                                            } else {
                                                Action::Enable
                                            },
                                        );
                                    }
                                    if newer && !expanded {
                                        if ghost(ui, t, "Update") {
                                            self.request_change(row.app, Action::Update);
                                        }
                                    } else if row.enabled && ghost(ui, t, "Open") {
                                        self.switch(n);
                                    }
                                }
                            });
                        });
                        if expanded && (row.version.is_some() || row.repair) {
                            ui.add_enabled_ui(self.busy.is_none(), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_space(42.);
                                    for op in row
                                        .actions()
                                        .into_iter()
                                        .filter(|a| *a != Action::Uninstall)
                                    {
                                        let permitted = match op {
                                            Action::Update => newer,
                                            Action::Reinstall | Action::Install => available,
                                            _ => true
                                        };
                                        let clicked = ui
                                            .add_enabled_ui(permitted, |ui| {
                                                button(ui, t, op.label(), None, Kind::Chip)
                                                    .on_disabled_hover_text(
                                                        "Refresh to check for a compatible release.",
                                                    )
                                                    .clicked()
                                            })
                                            .inner;
                                        if clicked {
                                            self.request_change(row.app, op);
                                        }
                                    }
                                    if let Some(version) = &row.previous {
                                        ui.label(label(
                                            format!("Previous  ·  {version}"),
                                            12.,
                                            t.muted,
                                        ));
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.add_space(42.);
                                    ui.label(heading("Uninstall", 12., t.text));
                                    let message = if row.managed_bytes > 0 {
                                        format!(
                                            "Free {} including rollback files. Keep all projects.",
                                            size(row.managed_bytes)
                                        )
                                    } else if row.bundled {
                                        "The included copy stays in the app for offline reinstall."
                                            .into()
                                    } else {
                                        "Remove this editor from your profile. Keep all projects."
                                            .into()
                                    };
                                    ui.label(label(message, 12., t.muted));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if button(ui, t, "Delete", None, Kind::Warning).clicked() {
                                            self.request_change(row.app, Action::Uninstall);
                                        }
                                    });
                                });
                            });
                            ui.add_space(4.);
                        }
                        line(ui, t);
                    });
                }
            });
        let footer = if self.store.updates.checking() {
            "Verifying available versions…"
        } else if self.store.updates.verified.is_none() {
            if self.store.updates.offline {
                if ghost(ui, t, "Choose editor folder…") {
                    self.bus.pick(crate::worker::Picker::Catalog);
                }
                "Choose the signed editor folder supplied with this build."
            } else {
                "Couldn’t verify the catalog. Check your connection and choose Refresh."
            }
        } else {
            "Switch an editor off to hide it. Manage downloads and previous versions without changing your projects."
        };
        ui.label(label(footer, 12., t.muted));
    }
}
