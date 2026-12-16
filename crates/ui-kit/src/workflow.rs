//! A quieter, numbered progression underneath the editor switcher.
use crate::{Icon, Palette, STEPS, bold, icon};
use egui::{
    Align2, CursorIcon, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Upcoming,
    Ready,
    Complete,
}

#[derive(Clone, Debug)]
pub struct Workflow {
    pub bounds: Rect,
    pub steps: [Rect; STEPS.len()],
    pub stages: [Stage; STEPS.len()],
    pub selected: Option<usize>,
}

const GUIDE: [&str; 5] = [
    "Add footage or find a take",
    "Choose a goal, length and style",
    "Edit the storyboards and approve previews",
    "Compare cuts and leave notes",
    "Choose formats and save your movies",
];

/// Each label and its number share a target. Upcoming steps can explain the
/// next action, but only an available step can change the current view.
pub fn workflow(
    ui: &mut Ui,
    t: Palette,
    active: usize,
    stages: [Stage; STEPS.len()],
    mut guide: impl FnMut(&Response, usize),
) -> Workflow {
    const INSET: f32 = 2.;
    const CONNECTOR: f32 = 8.;
    let font = bold(12.);
    let widths = STEPS.map(|name| {
        ui.painter()
            .layout_no_wrap(name.into(), font.clone(), t.text)
            .size()
            .x
            .ceil()
            + 48.
    });
    let width = widths.iter().sum::<f32>() + CONNECTOR * (STEPS.len() - 1) as f32 + 2. * INSET;
    let (bounds, group) = ui.allocate_exact_size(vec2(width, crate::CONTEXT_BAR), Sense::hover());
    let p = ui.painter();
    let mut x = bounds.left() + INSET;
    let mut selected = None;
    let steps = std::array::from_fn(|i| {
        let r = Rect::from_min_size(pos2(x, bounds.top() + INSET), vec2(widths[i], 32.));
        let on = i == active;
        let done = stages[i] == Stage::Complete;
        let open = stages[i] != Stage::Upcoming;
        let title = STEPS[i];
        let id = group.id.with(("studio step", i));
        let response = ui
            .interact(r, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| {
            WidgetInfo::selected(
                Role::Button,
                ui.is_enabled(),
                on,
                format!(
                    "Step {} of {} · {title}{}",
                    i + 1,
                    STEPS.len(),
                    if done {
                        " · Complete"
                    } else if open {
                        ""
                    } else {
                        " · Show next action"
                    }
                ),
            )
        });
        let hover = t.hover_amount(&response);
        if on {
            p.rect_filled(r, 4, t.selected);
            p.hline(
                r.left() + 6. ..=r.right() - 6.,
                r.bottom() - 1.,
                Stroke::new(2., t.accent),
            );
        } else if response.is_pointer_button_down_on() {
            p.rect_filled(r, 4, t.pressed);
        } else if hover > 0. {
            p.rect_filled(r, 4, t.hover.gamma_multiply(hover));
        }
        if response.has_focus() {
            p.rect_stroke(r, 4, Stroke::new(2., t.accent), StrokeKind::Inside);
        }
        let fg = if on {
            t.strong
        } else if response.hovered() || open {
            t.text
        } else {
            t.dim
        };
        let center = pos2(r.left() + 20., r.center().y);
        let (surface, ink) = if on {
            (t.strong, t.ink)
        } else if done {
            (t.well, t.strong)
        } else {
            (
                if t.light {
                    t.rail_edge.lerp_to_gamma(t.rail, 0.5)
                } else {
                    t.well
                },
                fg,
            )
        };
        p.circle_filled(center, 9., surface);
        if done && (!on || i == STEPS.len() - 1) {
            icon(p, center, 16., Icon::Check, ink);
        } else {
            p.text(
                center,
                Align2::CENTER_CENTER,
                (i + 1).to_string(),
                bold(11.),
                ink,
            );
        }
        p.text(
            pos2(r.left() + 37., center.y),
            Align2::LEFT_CENTER,
            title,
            font.clone(),
            fg,
        );
        if i + 1 < STEPS.len() {
            let start = r.right() + 2.;
            let end = r.right() + CONNECTOR - 2.;
            let color = if done { t.strong } else { t.rail_edge };
            p.line_segment(
                [pos2(start, center.y), pos2(end, center.y)],
                Stroke::new(1.5, color),
            );
        }
        if open {
            if response.on_hover_text(GUIDE[i]).clicked() {
                selected = Some(i);
            }
        } else {
            guide(&response, i);
        }
        x = r.right() + CONNECTOR;
        r
    });
    Workflow {
        bounds,
        steps,
        stages,
        selected,
    }
}
