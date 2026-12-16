//! A single, continuous control with predictable hit areas and keyboard focus.
use crate::{Icon, PERSONAS, Palette, bold, icon};
use egui::{
    Align2, Color32, ColorImage, CursorIcon, Id, Rect, Role, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, WidgetInfo, epaint::RectShape, pos2, vec2,
};

const GUIDE: [&str; 7] = [
    "Organize footage, plan and compare edits",
    "Trim shots and adjust the timeline",
    "Design titles and motion graphics",
    "Retouch stills and edit covers",
    "Mix music, voice and effects",
    "Draw shapes and edit logos",
    "Animate scenes and keyframes",
];

#[derive(Debug, Clone)]
pub struct Toolbar {
    pub bounds: Rect,
    pub tools: Vec<(usize, Rect)>,
    pub plus: Rect,
    pub selected: Option<usize>,
    pub open_store: bool,
}

/// The highlight is shared by the full-size toolbar and the theme previews.
/// A single tiny texture avoids a stack of overdrawn, aliased rounded rectangles.
pub fn highlight(ui: &Ui, rect: Rect, t: Palette) {
    let id = Id::unique(("tool finish", t.theme, t.light));
    let texture = ui.ctx().data(|data| data.get_temp::<TextureHandle>(id));
    let texture = texture.unwrap_or_else(|| {
        let mut img = ColorImage::filled([1, 96], t.accent);
        let top = t.accent.lerp_to_gamma(Color32::WHITE, 0.40);
        for (i, pixel) in img.pixels.iter_mut().enumerate() {
            let y = i as f32 / 95.;
            *pixel = if y < 0.42 {
                top.lerp_to_gamma(t.accent, y / 0.42)
            } else {
                t.accent
                    .lerp_to_gamma(t.gloss, ((y - 0.42) / 0.58).powf(1.45) * 0.86)
            };
        }
        let texture = ui
            .ctx()
            .load_texture("selected tool", img, TextureOptions::LINEAR);
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, texture.clone()));
        texture
    });
    let radius = (rect.height() / 2.).ceil() as u8;
    let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
    ui.painter().rect_filled(
        rect.translate(vec2(0., 1.)),
        radius,
        Color32::from_black_alpha(46),
    );
    ui.painter()
        .add(RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture.id(), uv));
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(0.8, Color32::from_white_alpha(64)),
        StrokeKind::Inside,
    );
}

fn segment(ui: &Ui, id: Id, r: Rect, title: &str, active: bool, t: Palette) -> egui::Response {
    let button = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    button.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), active, title));
    if !active {
        let hover = ui.ctx().animate_bool(id.with("hover"), button.hovered());
        if hover > 0. {
            ui.painter()
                .rect_filled(r, 20, t.well.gamma_multiply(hover));
        }
    }
    if button.has_focus() {
        ui.painter().rect_stroke(
            r.expand(1.5),
            20,
            Stroke::new(1.5, t.strong),
            StrokeKind::Outside,
        );
    }
    button
}

/// Preserve the glyph *and* label when the window narrows. Reduce internal
/// padding first, and only then scale type for the smallest supported widths.
pub fn toolbar(
    ui: &mut Ui,
    t: Palette,
    visible: &[usize],
    active: usize,
    sessions: [bool; PERSONAS.len()],
    max_width: f32,
) -> Toolbar {
    let count = visible.len() as f32;
    let width = |size| {
        visible
            .iter()
            .map(|&tool| {
                ui.painter()
                    .layout_no_wrap(PERSONAS[tool].into(), bold(size), t.text)
                    .size()
                    .x
                    .ceil()
            })
            .collect::<Vec<_>>()
    };
    let mut size = 13.5;
    let mut widths = width(size);
    let inset = 5.;
    let plus_width = 43.;
    let free = max_width - plus_width - inset * 2.;
    while size > 11.5 && free < widths.iter().sum::<f32>() + 42. * count {
        size -= 0.5;
        widths = width(size);
    }
    let glyph = size + 4.;
    let gap = if size > 12. { 7. } else { 5. };
    let extra = ((free - widths.iter().sum::<f32>()) / count)
        .clamp(glyph + gap + 8., glyph + gap + 32.)
        .floor();
    let total = widths.iter().sum::<f32>() + extra * count + inset * 2. + plus_width;
    let (bounds, background) = ui.allocate_exact_size(vec2(total, 46.), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        bounds,
        23,
        t.rail,
        Stroke::new(1., t.rail_edge),
        StrokeKind::Inside,
    );
    let mut x = bounds.left() + inset;
    let mut selected = None;
    let mut tools = Vec::with_capacity(visible.len());
    for (index, (&n, label_width)) in visible.iter().zip(widths).enumerate() {
        let r = Rect::from_min_size(
            pos2(x, bounds.top() + inset),
            vec2(label_width + extra, 36.),
        );
        tools.push((n, r));
        x = r.right();
        let on = active == n;
        let response = segment(ui, background.id.with(n), r, PERSONAS[n], on, t);
        if on {
            highlight(ui, r, t);
        }
        let color = if on {
            t.ink
        } else if response.hovered() {
            t.text
        } else {
            t.muted
        };
        let left = r.center().x - (glyph + gap + label_width) * 0.5;
        icon(
            painter,
            pos2(left + glyph * 0.5, r.center().y),
            glyph,
            Icon::persona(n),
            color,
        );
        painter.text(
            pos2(left + glyph + gap, r.center().y),
            Align2::LEFT_CENTER,
            PERSONAS[n],
            bold(size),
            color,
        );
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        };
        let mut tip = format!("{}   ·   {modifier}{}", GUIDE[n], index + 1);
        if sessions[n] {
            painter.circle_filled(
                pos2(r.center().x, r.bottom() - 4.5),
                2.,
                if on { t.ink } else { t.strong },
            );
            tip.push_str("\nFull editor open · Use Close session to free its memory");
        }
        if response.on_hover_text(tip).clicked() {
            selected = Some(n);
        }
    }
    let plus = Rect::from_center_size(
        pos2(bounds.right() - inset - 18., bounds.center().y),
        vec2(36., 36.),
    );
    let divider = bounds.center().y;
    painter.vline(
        x + 3.,
        divider - 10. ..=divider + 10.,
        Stroke::new(1., t.rail_edge),
    );
    let add = segment(
        ui,
        background.id.with("add"),
        plus,
        "Manage modules",
        false,
        t,
    );
    icon(
        painter,
        plus.center(),
        18.,
        Icon::Plus,
        if add.hovered() { t.strong } else { t.muted },
    );
    let open_store = add
        .on_hover_text("Manage editors, agents and updates")
        .clicked();
    Toolbar {
        bounds,
        tools,
        plus,
        selected,
        open_store,
    }
}

pub fn toggle(ui: &mut Ui, t: Palette, labels: [&str; 2], selected: bool, tips: [&str; 2]) -> bool {
    let (bounds, group) = ui.allocate_exact_size(vec2(134., 34.), Sense::hover());
    ui.painter().rect(
        bounds,
        17,
        t.rail,
        Stroke::new(1., t.edge),
        StrokeKind::Inside,
    );
    let mut choice = selected;
    for (n, text) in labels.iter().enumerate() {
        let on = (n == 1) == selected;
        let r = Rect::from_min_size(bounds.min + vec2(3. + 64. * n as f32, 3.), vec2(64., 28.));
        let response = segment(ui, group.id.with(n), r, text, on, t);
        if on {
            ui.painter().rect_filled(r, 14, t.selected);
        }
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            text,
            bold(12.5),
            if on { t.strong } else { t.muted },
        );
        if response.on_hover_text(tips[n]).clicked() {
            choice = n == 1;
        }
    }
    choice
}
