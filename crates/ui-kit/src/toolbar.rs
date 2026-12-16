//! A single, continuous control with predictable hit areas and keyboard focus.
use crate::{Icon, PERSONAS, Palette, bold, icon};
use egui::{
    Align2, CursorIcon, Id, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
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

/// The active segment is flat so the glyph and caption keep one contrast
/// ratio across the entire hit area, including at the two curved ends.
pub fn highlight(ui: &Ui, rect: Rect, t: Palette) {
    ui.painter().rect_filled(rect, 6, t.accent);
}

fn segment(ui: &Ui, id: Id, r: Rect, title: &str, active: bool, t: Palette) -> egui::Response {
    let button = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    button.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), active, title));
    let hover = t.hover_amount(&button);
    if !active && (hover > 0. || button.is_pointer_button_down_on()) {
        let surface = if button.is_pointer_button_down_on() {
            t.pressed
        } else {
            t.hover.gamma_multiply(hover)
        };
        ui.painter().rect_filled(r, 5, surface);
    }
    if button.has_focus() {
        ui.painter().rect_stroke(
            r.expand(1.),
            6,
            Stroke::new(2., t.accent),
            StrokeKind::Outside,
        );
    }
    button
}

/// Keep labels at their design size. Condense padding before moving
/// inactive titles into the tooltip on unusually narrow viewports.
pub fn toolbar(
    ui: &mut Ui,
    t: Palette,
    visible: &[usize],
    active: usize,
    sessions: [bool; PERSONAS.len()],
    max_width: f32,
) -> Toolbar {
    let count = visible.len().max(1) as f32;
    let mut widths: Vec<f32> = visible
        .iter()
        .map(|&n| {
            ui.painter()
                .layout_no_wrap(PERSONAS[n].into(), bold(12.), t.text)
                .size()
                .x
                .ceil()
        })
        .collect();
    let (inset, plus_width, glyph, gap) = (3., 35., 16., 4.);
    let free = max_width - plus_width - 2. * inset;
    let mut required = widths.iter().sum::<f32>() + 32. * count;
    for (&n, width) in visible.iter().zip(&mut widths).rev() {
        if required <= free {
            break;
        }
        if n != active {
            required -= *width;
            *width = 0.;
        }
    }
    let extra = ((free - widths.iter().sum::<f32>()) / count)
        .clamp(32., 44.)
        .floor();
    let total = widths.iter().sum::<f32>() + extra * count + inset * 2. + plus_width;
    let (bounds, background) = ui.allocate_exact_size(vec2(total, 36.), Sense::hover());
    let painter = ui.painter();
    painter.rect(bounds, 8, t.well, t.divider(ui), StrokeKind::Inside);
    let mut x = bounds.left() + inset;
    let mut selected = None;
    let mut tools = Vec::with_capacity(visible.len());
    for (index, (&n, label_width)) in visible.iter().zip(widths).enumerate() {
        let r = Rect::from_min_size(
            pos2(x, bounds.top() + inset),
            vec2(label_width + extra, 30.),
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
        let left = r.center().x
            - (glyph
                + if label_width > 0. {
                    gap + label_width
                } else {
                    0.
                })
                * 0.5;
        icon(
            painter,
            pos2(left + glyph * 0.5, r.center().y),
            glyph,
            Icon::persona(n),
            color,
        );
        if label_width > 0. {
            painter.text(
                pos2(left + glyph + gap, r.center().y),
                Align2::LEFT_CENTER,
                PERSONAS[n],
                bold(12.),
                color,
            );
        }
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        };
        let mut tip = format!(
            "{}   ·   {modifier}{}\n{}",
            PERSONAS[n],
            index + 1,
            GUIDE[n]
        );
        if sessions[n] {
            tip.push_str("\nUnsaved changes");
            painter.circle_filled(
                pos2(r.right() - 5., r.top() + 5.),
                2.,
                if on { t.ink } else { t.warning },
            );
        }
        if response.on_hover_text(tip).clicked() {
            selected = Some(n);
        }
    }
    let plus = Rect::from_center_size(
        pos2(bounds.right() - inset - 15., bounds.center().y),
        vec2(30., 30.),
    );
    let divider = bounds.center().y;
    painter.vline(
        x + 3.,
        divider - 8. ..=divider + 8.,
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
        16.,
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
    let (bounds, group) = ui.allocate_exact_size(vec2(118., 28.), Sense::hover());
    ui.painter().rect(
        bounds,
        6,
        t.well,
        Stroke::new(1., t.edge),
        StrokeKind::Inside,
    );
    let mut choice = selected;
    for (n, text) in labels.iter().enumerate() {
        let on = (n == 1) == selected;
        let r = Rect::from_min_size(bounds.min + vec2(2. + 57. * n as f32, 2.), vec2(57., 24.));
        let response = segment(ui, group.id.with(n), r, text, on, t);
        if on {
            ui.painter().rect_filled(r, 4, t.selected);
        }
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            text,
            bold(12.),
            if on { t.strong } else { t.muted },
        );
        if response.on_hover_text(tips[n]).clicked() {
            choice = n == 1;
        }
    }
    choice
}
