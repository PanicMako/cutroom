use crate::{Icon, Palette, bold, icon, regular};
use egui::{
    Align2, Color32 as C, Frame, Margin, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    Ghost,
    Active,
    Chip,
    On,
    Warning,
}
pub fn button(ui: &mut Ui, t: Palette, text: &str, glyph: Option<Icon>, kind: Kind) -> Response {
    named_button(ui, t, text, glyph, kind, text)
}

/// Preserve the accessible name when the visible caption collapses to an icon.
pub fn named_button(
    ui: &mut Ui,
    t: Palette,
    text: &str,
    glyph: Option<Icon>,
    kind: Kind,
    name: &str,
) -> Response {
    let compact = matches!(kind, Kind::Chip | Kind::On);
    let pad = if compact || kind == Kind::Ghost {
        8.
    } else {
        12.
    };
    let font = if compact || kind == Kind::Ghost {
        regular(12.)
    } else {
        bold(12.)
    };
    let gap = if glyph.is_some() { 20. } else { 0. };
    let height = if compact {
        crate::COMPACT
    } else {
        crate::CONTROL
    };
    let width = if text.is_empty() {
        height
    } else {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font.clone(), t.text)
            .size()
            .x
            .ceil()
            + 2. * pad
            + gap
    };
    let (r, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| {
        if matches!(kind, Kind::Active | Kind::On | Kind::Chip) {
            WidgetInfo::selected(Role::Button, ui.is_enabled(), kind != Kind::Chip, name)
        } else {
            WidgetInfo::labeled(Role::Button, ui.is_enabled(), name)
        }
    });
    if ui.is_rect_visible(r) {
        let hover = t.hover_amount(&response);
        let down = response.is_pointer_button_down_on();
        let primary = kind == Kind::Primary;
        let selected = matches!(kind, Kind::Active | Kind::On);
        let (base, mut fg, mut edge) = match kind {
            Kind::Primary => (t.accent, t.ink, C::TRANSPARENT),
            Kind::Active | Kind::On => (t.selected, t.accent, t.accent.gamma_multiply(0.6)),
            Kind::Ghost => (
                C::TRANSPARENT,
                t.muted.lerp_to_gamma(t.text, hover),
                C::TRANSPARENT,
            ),
            Kind::Warning => (t.card, t.error, t.edge),
            Kind::Chip => (t.card, t.muted, t.edge),
            Kind::Secondary => (t.card, t.text, t.rail_edge),
        };
        let bg = if !response.enabled() {
            fg = t.muted;
            edge = t.edge;
            if kind == Kind::Ghost {
                C::TRANSPARENT
            } else {
                t.card
            }
        } else if primary {
            if down {
                base.lerp_to_gamma(t.ink, 0.12)
            } else {
                base.lerp_to_gamma(if t.light { C::BLACK } else { C::WHITE }, 0.11 * hover)
            }
        } else if down {
            t.pressed
        } else if kind == Kind::Ghost {
            t.hover.gamma_multiply(hover)
        } else {
            base.lerp_to_gamma(t.hover, if selected { hover * 0.44 } else { hover })
        };
        let p = ui.painter();
        p.rect(r, 4, bg, Stroke::new(1., edge), StrokeKind::Inside);
        if response.has_focus() {
            p.rect_stroke(
                r.expand(1.),
                5,
                Stroke::new(2., t.accent),
                StrokeKind::Outside,
            );
        }
        if let Some(i) = glyph {
            let x = if text.is_empty() {
                r.center().x
            } else {
                r.left() + pad + 8.
            };
            icon(p, pos2(x, r.center().y), 16., i, fg);
        }
        if !text.is_empty() {
            p.text(
                r.center() + vec2(gap * 0.5, 0.),
                Align2::CENTER_CENTER,
                text,
                font,
                fg,
            );
        }
    }
    if response.enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response.on_disabled_hover_text(format!("{name} is unavailable for this selection."))
    }
}

pub fn action(ui: &mut Ui, t: Palette, text: &str) -> bool {
    button(ui, t, text, None, Kind::Primary).clicked()
}
pub fn ghost(ui: &mut Ui, t: Palette, text: &str) -> bool {
    button(ui, t, text, None, Kind::Ghost).clicked()
}
pub fn glyph(ui: &mut Ui, t: Palette, what: Icon, tip: &str) -> bool {
    named_button(ui, t, "", Some(what), Kind::Ghost, tip)
        .on_hover_text(tip)
        .clicked()
}

/// Read custom-painted copy in the same logical order as the nearby controls.
pub fn painted_label(
    ui: &mut Ui,
    at: egui::Pos2,
    align: Align2,
    text: &str,
    font: egui::FontId,
    color: C,
) {
    let rect = ui.painter().text(at, align, text, font, color);
    let response = ui.allocate_rect(rect, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, ui.is_enabled(), text));
}
pub fn choice(ui: &mut Ui, t: Palette, text: &str, selected: bool) -> bool {
    button(
        ui,
        t,
        text,
        None,
        if selected { Kind::On } else { Kind::Chip },
    )
    .clicked()
}
pub fn card(t: Palette, pad: i8) -> Frame {
    Frame::NONE
        .fill(t.card)
        .inner_margin(Margin::same(pad.min(12)))
        .corner_radius(4)
        .stroke(Stroke::new(1., t.edge))
}
pub fn pill(ui: &mut Ui, text: &str, color: C) {
    let font = bold(11.);
    let galley = ui.painter().layout_no_wrap(text.into(), font, color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(12., 4.), Sense::hover());
    ui.painter()
        .rect_filled(rect, 3, color.gamma_multiply(0.12));
    ui.painter().galley(rect.min + vec2(6., 2.), galley, color);
}
pub fn line(ui: &mut Ui, t: Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().hline(r.x_range(), r.top(), t.divider(ui));
}
pub fn duration(secs: f64) -> String {
    let s = secs.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
pub fn image(ui: &Ui, texture: &egui::TextureHandle, rect: Rect, radius: u8) {
    let [width, height] = texture.size();
    let aspect = width as f32 / height as f32;
    let target = rect.aspect_ratio();
    let scale = vec2((target / aspect).min(1.), (aspect / target).min(1.));
    let uv = Rect::from_center_size(pos2(0.5, 0.5), scale);
    egui::Image::from_texture(texture)
        .uv(uv)
        .corner_radius(radius.min(4))
        .paint_at(ui, rect);
}
#[test]
fn duration_carries_rounded_seconds() {
    assert_eq!(duration(59.89), "1:00");
    assert_eq!(duration(185.), "3:05");
}
