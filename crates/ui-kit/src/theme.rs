//! Shell tokens. The surface palette is independent of the selected accent.
use egui::{
    Color32 as C, Context, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke,
    TextStyle, Visuals, vec2,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const TOP_BAR: f32 = 44.;
pub const CONTEXT_BAR: f32 = 36.;
pub const STATUS_BAR: f32 = 24.;
pub const PANEL_TABS: f32 = 32.;
pub const CONTROL: f32 = 28.;
pub const COMPACT: f32 = 24.;
pub const HOVER_TIME: f32 = 0.120;
pub const OVERLAY_TIME: f32 = 0.140;
pub const PANEL_TIME: f32 = 0.180;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    #[serde(alias = "sky", alias = "graphite")]
    Blue,
    #[serde(alias = "mint")]
    Teal,
    #[serde(alias = "iris")]
    Violet,
    #[serde(alias = "apricot")]
    Amber,
    Rose,
}
impl Accent {
    pub const ALL: [Self; 5] = [
        Self::Blue,
        Self::Teal,
        Self::Violet,
        Self::Amber,
        Self::Rose,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Teal => "Teal",
            Self::Violet => "Violet",
            Self::Amber => "Amber",
            Self::Rose => "Rose",
        }
    }
    pub fn color(self, light: bool) -> C {
        let (dark, bright) = match self {
            Self::Blue => ("85B7FF", "2059B7"),
            Self::Teal => ("69D6C4", "006B60"),
            Self::Violet => ("BDA5FF", "6941C4"),
            Self::Amber => ("F2BC6C", "8A4D05"),
            Self::Rose => ("FFA2B6", "A52851"),
        };
        rgb(if light { bright } else { dark })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    #[serde(alias = "theme")]
    pub accent: Accent,
    pub light: bool,
    pub reduced_motion: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub choice: Accent,
    pub light: bool,
    pub reduced_motion: bool,
    pub rail: C,
    pub rail_edge: C,
    pub bg: C,
    pub panel: C,
    pub card: C,
    pub well: C,
    pub monitor: C,
    pub edge: C,
    pub hover: C,
    pub pressed: C,
    pub text: C,
    pub muted: C,
    pub dim: C,
    pub disabled: C,
    pub accent: C,
    pub strong: C,
    pub selected: C,
    pub ink: C,
    pub violet: C,
    pub warning: C,
    pub error: C,
    pub complete: C,
}
pub fn rgb(color: &str) -> C {
    let v = u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap();
    C::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
impl Palette {
    pub fn new(light: bool) -> Self {
        Self::from_appearance(Appearance {
            light,
            ..Default::default()
        })
    }
    pub fn appearance(self) -> Appearance {
        Appearance {
            accent: self.choice,
            light: self.light,
            reduced_motion: self.reduced_motion,
        }
    }
    pub fn from_appearance(
        Appearance {
            light,
            accent: choice,
            reduced_motion,
        }: Appearance,
    ) -> Self {
        let pair = |dark, bright| rgb(if light { bright } else { dark });
        let panel = pair("232427", "F4F5F7");
        let accent = choice.color(light);
        Self {
            choice,
            light,
            reduced_motion,
            bg: pair("161719", "D9DBDF"),
            rail: pair("1C1D20", "E6E8EB"),
            panel,
            card: pair("2C2D31", "FFFFFF"),
            well: pair("191A1D", "FFFFFF"),
            monitor: pair("101114", "242528"),
            edge: pair("383A3F", "CFD2D8"),
            rail_edge: pair("50535A", "A5AAB2"),
            hover: pair("35373C", "E1E4E9"),
            pressed: pair("41444B", "CDD2DB"),
            text: pair("F1F2F4", "191B20"),
            muted: pair("C4C7CE", "40454F"),
            dim: pair("ADB1BB", "505761"),
            disabled: pair("828690", "777E89"),
            accent,
            strong: accent,
            selected: panel.lerp_to_gamma(accent, 0.16),
            ink: pair("0A111D", "FFFFFF"),
            violet: Accent::Violet.color(light),
            warning: pair("FFD18A", "824A00"),
            error: pair("FF9997", "AB232F"),
            complete: pair("83DDB5", "076344"),
        }
    }
    pub fn hover_amount(self, response: &egui::Response) -> f32 {
        let target = response.hovered() && response.enabled();
        if self.reduced_motion {
            return f32::from(target);
        }
        response.ctx.animate_bool_with_time_and_easing(
            response.id.with("hover"),
            target,
            HOVER_TIME,
            egui::emath::easing::cubic_out,
        )
    }
    pub fn divider(self, ui: &egui::Ui) -> Stroke {
        Stroke::new(1. / ui.ctx().pixels_per_point(), self.edge)
    }
    pub fn overlay_shadow(self) -> egui::epaint::Shadow {
        egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: C::from_black_alpha(77),
        }
    }
    pub fn apply(self, ctx: &Context) {
        ctx.set_theme(if self.light {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        });
        let mut v = if self.light {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        v.window_corner_radius = egui::CornerRadius::same(10);
        v.menu_corner_radius = egui::CornerRadius::same(6);
        v.window_shadow = egui::epaint::Shadow {
            offset: [0, 3],
            blur: 10,
            spread: 0,
            color: C::from_black_alpha(61),
        };
        v.popup_shadow = v.window_shadow;
        v.panel_fill = self.panel;
        v.window_fill = self.panel;
        v.extreme_bg_color = self.well;
        v.faint_bg_color = self.card;
        v.override_text_color = Some(self.text);
        v.selection.bg_fill = self.selected;
        v.selection.stroke = Stroke::new(1., self.accent);
        v.hyperlink_color = self.accent;
        v.window_stroke = Stroke::new(1., self.edge);
        v.warn_fg_color = self.warning;
        v.error_fg_color = self.error;
        v.disabled_alpha = 0.62;
        for (w, bg, border, text) in [
            (
                &mut v.widgets.noninteractive,
                self.panel,
                self.edge,
                self.muted,
            ),
            (
                &mut v.widgets.inactive,
                self.well,
                self.rail_edge,
                self.muted,
            ),
            (&mut v.widgets.hovered, self.hover, self.dim, self.text),
            (&mut v.widgets.active, self.pressed, self.accent, self.text),
            (&mut v.widgets.open, self.selected, self.accent, self.accent),
        ] {
            w.corner_radius = egui::CornerRadius::same(4);
            w.expansion = 0.;
            w.bg_fill = bg;
            w.weak_bg_fill = bg;
            w.bg_stroke = Stroke::new(1., border);
            w.fg_stroke = Stroke::new(1.5, text);
        }
        v.widgets.inactive.weak_bg_fill = self.card;
        ctx.set_visuals(v);
        ctx.global_style_mut(|style| {
            style.spacing.item_spacing = vec2(8., 4.);
            style.spacing.window_margin = egui::Margin::same(16);
            style.spacing.menu_margin = egui::Margin::same(4);
            style.spacing.button_padding = vec2(8., 4.);
            style.spacing.interact_size = vec2(COMPACT, COMPACT);
            style.spacing.slider_width = 136.;
            style.spacing.combo_height = 264.;
            style.spacing.icon_width = 16.;
            style.spacing.icon_spacing = 4.;
            style.spacing.indent = 16.;
            style.interaction.tooltip_delay = 0.35;
            style.interaction.resize_grab_radius_side = 3.;
            style.animation_time = if self.reduced_motion {
                0.
            } else {
                OVERLAY_TIME
            };
            style.text_styles.insert(TextStyle::Body, regular(13.));
            style.text_styles.insert(TextStyle::Small, regular(11.));
            style.text_styles.insert(TextStyle::Button, bold(12.));
            style.text_styles.insert(TextStyle::Heading, bold(16.));
            style
                .text_styles
                .insert(TextStyle::Monospace, FontId::monospace(12.));
        });
    }
}
pub fn fonts(ctx: &Context) {
    let mut defs = FontDefinitions::default();
    defs.font_data.insert(
        "book".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Interface-Book.ttf"
        ))),
    );
    defs.font_data.insert(
        "semibold".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/Interface-Semibold.ttf"
        ))),
    );
    defs.font_data.insert(
        "devanagari".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/NotoSansDevanagari.ttf"
        ))),
    );
    let mut faces = defs.families[&FontFamily::Proportional].clone();
    faces.push("devanagari".into());
    faces.insert(0, "book".into());
    defs.families
        .insert(FontFamily::Proportional, faces.clone());
    faces.insert(0, "semibold".into());
    defs.families
        .insert(FontFamily::Name("strong".into()), faces);
    ctx.set_fonts(defs);
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}
pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn label(text: impl Into<String>, size: f32, color: C) -> RichText {
    RichText::new(text).font(regular(size)).color(color)
}
pub fn heading(text: impl Into<String>, size: f32, color: C) -> RichText {
    RichText::new(text).font(bold(size)).color(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_fonts_cover_hindi_filenames_captions_and_shortcuts() {
        let ctx = Context::default();
        fonts(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            ui.fonts_mut(|fonts| {
                for face in [regular(13.), bold(12.)] {
                    for ch in "सुबह कहानी हिन्दी फ़ाइल १२३ ⌘⇧".chars()
                    {
                        assert!(fonts.has_glyph(&face, ch), "Missing {ch:?} in {face:?}");
                    }
                }
            });
        });
        output.textures_delta.clear();
    }
    fn ratio(a: C, b: C) -> f32 {
        fn luma(c: C) -> f32 {
            let linear = |v: u8| {
                let v = v as f32 / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
        }
        let (x, y) = (luma(a), luma(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }
    #[test]
    fn accents_leave_all_surfaces_neutral_and_preserve_contrast() {
        for light in [false, true] {
            let neutral = Palette::new(light);
            let mut colors = std::collections::HashSet::new();
            for accent in Accent::ALL {
                let p = Palette::from_appearance(Appearance {
                    accent,
                    light,
                    reduced_motion: false,
                });
                assert_eq!(
                    [p.bg, p.rail, p.panel, p.well, p.card],
                    [
                        neutral.bg,
                        neutral.rail,
                        neutral.panel,
                        neutral.well,
                        neutral.card
                    ]
                );
                assert!(colors.insert(p.accent));
                for fg in [
                    p.text, p.muted, p.dim, p.accent, p.warning, p.error, p.complete,
                ] {
                    assert!(ratio(fg, p.panel) >= 4.5, "{fg:?} in {p:?}");
                }
                assert!(ratio(p.ink, p.accent) >= 4.5);
                assert!(ratio(p.accent, p.rail) >= 3.);
                assert!(ratio(p.accent, p.selected) >= 4.5);
            }
        }
    }
}
