use egui::{
    Color32 as C, Context, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke,
    TextStyle, Visuals, vec2,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Each finish has light and dark surfaces, with one shared navigation layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Sky,
    Mint,
    Iris,
    Apricot,
    Graphite,
}
impl Theme {
    pub const ALL: [Self; 5] = [
        Self::Sky,
        Self::Mint,
        Self::Iris,
        Self::Apricot,
        Self::Graphite,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Sky => "Sky",
            Self::Mint => "Mint",
            Self::Iris => "Iris",
            Self::Apricot => "Apricot",
            Self::Graphite => "Graphite",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    pub theme: Theme,
    pub light: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub theme: Theme,
    pub rail: C,
    pub rail_edge: C,
    pub gloss: C,
    pub bg: C,
    pub panel: C,
    pub card: C,
    pub well: C,
    pub edge: C,
    pub text: C,
    pub muted: C,
    pub dim: C,
    pub accent: C,
    pub strong: C,
    pub selected: C,
    pub ink: C,
    pub violet: C,
    pub warning: C,
    pub light: bool,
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
            theme: self.theme,
            light: self.light,
        }
    }
    pub fn from_appearance(Appearance { light, theme }: Appearance) -> Self {
        let brand = &*project::BRAND;
        let ink = rgb(&brand.ink);
        let paper = rgb(&brand.paper);
        // Separate surfaces and high-contrast text accents for both modes.
        let (accent, gloss, dark_ink, dark_base, panel, card, well, dim, bright, light_accent) =
            match theme {
                Theme::Sky => (
                    "A9C5FF", "6188CF", "0B1935", "111318", "191C22", "20242C", "282D38", "9AA5B6",
                    "F4F6FB", "2456AD",
                ),
                Theme::Mint => (
                    brand.accent.as_str(),
                    "4CCEA2",
                    "06291E",
                    "0E1617",
                    "152023",
                    "1C292B",
                    "253337",
                    "98B1B1",
                    "F2F8F6",
                    "09664E",
                ),
                Theme::Iris => (
                    "D4B9FF", "A371E3", "271039", "17141E", "201C29", "292334", "322B40", "AFA1BF",
                    "F8F5FC", "7142A9",
                ),
                Theme::Apricot => (
                    "FFC18F", "ED886F", "321B12", "1B1615", "231E1D", "302725", "3D312F", "BDA7A0",
                    "FCF6F1", "9D4324",
                ),
                Theme::Graphite => (
                    "E3E5EA", "A9ADB5", "131519", "121314", "1B1C1D", "242527", "2E3032", "AAABB0",
                    "F5F5F6", "33363B",
                ),
            };
        let accent = rgb(accent);
        let strong = if light { rgb(light_accent) } else { accent };
        let surface = rgb(dark_base);
        let panel = if light { C::WHITE } else { rgb(panel) };
        Self {
            theme,
            light,
            rail: if light {
                rgb(bright).lerp_to_gamma(strong, 0.045)
            } else {
                surface.lerp_to_gamma(C::BLACK, 0.70)
            },
            rail_edge: if light {
                rgb("CDD3DE").lerp_to_gamma(strong, 0.12)
            } else {
                rgb(well).lerp_to_gamma(rgb(dim), 0.18)
            },
            gloss: rgb(gloss),
            bg: if light { rgb(bright) } else { surface },
            panel,
            card: if light { C::WHITE } else { rgb(card) },
            well: if light {
                rgb(bright).lerp_to_gamma(strong, 0.045)
            } else {
                rgb(well)
            },
            edge: if light {
                rgb("E1E5EC").lerp_to_gamma(strong, 0.055)
            } else {
                rgb(well).lerp_to_gamma(rgb(dim), 0.095)
            },
            text: if light { ink } else { paper },
            muted: if light {
                rgb("4B5567")
            } else {
                rgb(dim).lerp_to_gamma(paper, 0.38)
            },
            dim: if light { rgb("616A79") } else { rgb(dim) },
            accent,
            strong,
            selected: panel.lerp_to_gamma(strong, if light { 0.11 } else { 0.16 }),
            ink: rgb(dark_ink),
            violet: if light { rgb("7050BE") } else { rgb("C6B4FF") },
            warning: if light { rgb("934500") } else { rgb("FFC38C") },
        }
    }
    pub fn apply(self, ctx: &Context) {
        let mut visuals = if self.light {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        visuals.window_corner_radius = egui::CornerRadius::same(24);
        visuals.menu_corner_radius = egui::CornerRadius::same(17);
        visuals.window_shadow = egui::epaint::Shadow {
            offset: [0, 10],
            blur: 40,
            spread: 2,
            color: C::from_black_alpha(if self.light { 44 } else { 128 }),
        };
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::same(12);
        }
        visuals.panel_fill = self.bg;
        visuals.window_fill = self.panel;
        visuals.extreme_bg_color = self.well;
        visuals.faint_bg_color = self.card;
        visuals.override_text_color = Some(self.text);
        visuals.selection.bg_fill = self.selected;
        visuals.selection.stroke = Stroke::new(1., self.strong);
        visuals.hyperlink_color = self.strong;
        visuals.window_stroke = Stroke::new(1., self.edge);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., self.edge);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1., self.muted);
        visuals.widgets.open.weak_bg_fill = self.card;
        visuals.widgets.open.bg_fill = self.card;
        visuals.widgets.inactive.bg_fill = self.well;
        visuals.widgets.inactive.weak_bg_fill = self.well;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1., self.edge);
        visuals.widgets.hovered.bg_fill = self.selected;
        visuals.widgets.hovered.weak_bg_fill = self.selected;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1., self.strong);
        visuals.widgets.active.bg_fill = self.selected;
        visuals.widgets.active.bg_stroke = Stroke::new(1., self.strong);
        ctx.set_visuals(visuals);
        ctx.global_style_mut(|style| {
            style.spacing.item_spacing = vec2(8., 8.);
            style.spacing.window_margin = egui::Margin::same(18);
            style.spacing.menu_margin = egui::Margin::same(10);
            style.animation_time = 0.14;
            style.spacing.button_padding = vec2(12., 7.);
            style.spacing.interact_size = vec2(24., 28.);
            style.spacing.slider_width = 148.;
            style.text_styles.insert(TextStyle::Body, regular(14.));
            style.text_styles.insert(TextStyle::Small, regular(12.));
            style.text_styles.insert(TextStyle::Button, bold(13.));
            style.text_styles.insert(TextStyle::Heading, bold(22.));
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
    let mut faces = defs.families[&FontFamily::Proportional].clone();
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
