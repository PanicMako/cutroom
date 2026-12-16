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
    let small = matches!(kind, Kind::Chip | Kind::On);
    let pad = if small { 11. } else { 14. };
    let font = if small { regular(12.5) } else { bold(13.) };
    let gap = if glyph.is_some() {
        if text.is_empty() { 17. } else { 24. }
    } else {
        0.
    };
    let width = if text.is_empty() {
        34.
    } else {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font.clone(), t.text)
            .size()
            .x
            .ceil()
            + 2. * pad
            + gap
    };
    let (r, response) =
        ui.allocate_exact_size(vec2(width, if small { 30. } else { 35. }), Sense::click());
    response.widget_info(|| {
        if matches!(kind, Kind::Active | Kind::On) {
            WidgetInfo::selected(Role::Button, ui.is_enabled(), true, name)
        } else {
            WidgetInfo::labeled(Role::Button, ui.is_enabled(), name)
        }
    });
    let hovered = response.hovered();
    let (bg, fg, edge) = match kind {
        Kind::Primary => (
            if hovered {
                t.accent.lerp_to_gamma(C::WHITE, 0.22)
            } else {
                t.accent
            },
            t.ink,
            C::TRANSPARENT,
        ),
        Kind::Active | Kind::On => (
            t.selected,
            t.strong,
            if small {
                t.strong.gamma_multiply(0.45)
            } else {
                C::TRANSPARENT
            },
        ),
        Kind::Ghost => (
            if hovered { t.well } else { C::TRANSPARENT },
            if hovered { t.text } else { t.muted },
            C::TRANSPARENT,
        ),
        Kind::Warning => (t.well, t.warning, t.edge),
        _ => (
            if hovered { t.well } else { t.card },
            if small { t.muted } else { t.text },
            if hovered { t.dim } else { t.edge },
        ),
    };
    if ui.is_rect_visible(r) {
        let painter = ui.painter();
        painter.rect(
            r,
            if small { 15 } else { 18 },
            bg,
            Stroke::new(1., if response.has_focus() { t.strong } else { edge }),
            StrokeKind::Inside,
        );
        if let Some(i) = glyph {
            let x = if text.is_empty() {
                r.center().x
            } else {
                r.left() + pad + 8.
            };
            icon(painter, pos2(x, r.center().y), 17., i, fg);
        }
        if !text.is_empty() {
            painter.text(
                r.center() + vec2(gap * 0.5, 0.),
                Align2::CENTER_CENTER,
                text,
                font,
                fg,
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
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
        .inner_margin(Margin::same(pad))
        .corner_radius(21)
        .stroke(Stroke::new(1., t.edge))
}
pub fn pill(ui: &mut Ui, text: &str, color: C) {
    let font = bold(11.);
    let galley = ui.painter().layout_no_wrap(text.into(), font, color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(16., 8.), Sense::hover());
    ui.painter()
        .rect_filled(rect, 12, color.gamma_multiply(0.12));
    ui.painter().galley(rect.min + vec2(8., 4.), galley, color);
}
pub fn line(ui: &mut Ui, t: Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter()
        .hline(r.x_range(), r.top(), Stroke::new(1., t.edge));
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
        .corner_radius(radius)
        .paint_at(ui, rect);
}
#[test]
fn duration_carries_rounded_seconds() {
    assert_eq!(duration(59.89), "1:00");
    assert_eq!(duration(185.), "3:05");
}
