use egui::{
    Color32 as C, Context, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke,
    TextStyle, Visuals, vec2,
};
use std::sync::Arc;
#[derive(Clone, Copy, Debug)]
pub struct Palette {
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
        let brand = &*project::BRAND;
        let ink = rgb(&brand.ink);
        let paper = rgb(&brand.paper);
        let accent = rgb(&brand.accent);
        if light {
            Self {
                bg: paper,
                panel: C::WHITE,
                card: C::WHITE,
                well: rgb("EFF2F6"),
                edge: rgb("DDE2E8"),
                text: ink,
                muted: rgb("49576A"),
                dim: rgb("626F80"),
                strong: rgb("08734E"),
                selected: rgb("D9F5E8"),
                accent,
                ink,
                violet: rgb("7050BE"),
                warning: rgb("945007"),
                light,
            }
        } else {
            Self {
                bg: ink,
                panel: rgb("161B23"),
                card: rgb("1C222D"),
                well: rgb("212936"),
                edge: rgb("2C3543"),
                text: paper,
                muted: rgb("B0BAC9"),
                dim: rgb("8F9BAE"),
                strong: accent,
                selected: rgb("1C3935"),
                accent,
                ink,
                violet: rgb("BCAAFA"),
                warning: rgb("FFBF7A"),
                light,
            }
        }
    }
    pub fn apply(self, ctx: &Context) {
        let mut visuals = if self.light {
            Visuals::light()
        } else {
            Visuals::dark()
        };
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
