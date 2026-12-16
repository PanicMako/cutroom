//! Small resolution-independent illustrations for the six empty workspaces.
use crate::{Icon, Palette, bold, icon, rgb};
use egui::{Align2, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, vec2};

pub fn tool_art(p: &Painter, c: Pos2, t: Palette, tab: usize) {
    let point = |x, y| c + vec2(x, y);
    let rect = |x, y, w, h| Rect::from_center_size(point(x, y), vec2(w, h));
    let a = t.accent;
    let ink = t.ink;
    let mint = rgb("7DDDBC");
    let lilac = rgb("BDA5FF");
    let orange = rgb("FFBD7C");
    for y in -5i32..=5 {
        for x in -13i32..=13 {
            let d = (x as f32 / 14.).powi(2) + (y as f32 / 6.).powi(2);
            if d <= 1. {
                p.circle_filled(
                    point(x as f32 * 12., y as f32 * 12.),
                    1.35,
                    t.strong.gamma_multiply((1. - d) * 0.44),
                );
            }
        }
    }
    match tab {
        1 => {
            let edge = Stroke::new(2., t.panel);
            p.rect(rect(0., -16., 111., 70.), 15, a, edge, StrokeKind::Inside);
            p.rect_stroke(
                rect(0., -16., 90., 50.),
                9,
                Stroke::new(1.6, ink),
                StrokeKind::Inside,
            );
            p.add(Shape::convex_polygon(
                vec![point(-6., -26.), point(10., -16.), point(-6., -6.)],
                ink,
                Stroke::NONE,
            ));
            for (x, width, col) in [(-55., 48., mint), (0., 60., lilac), (55., 48., orange)] {
                p.rect(rect(x, 30., width, 19.), 6, col, edge, StrokeKind::Inside);
            }
            p.line_segment(
                [point(-15., 18.), point(-15., 49.)],
                Stroke::new(3., t.text),
            );
            p.circle_filled(point(-15., 16.), 5., t.text);
        }
        2 => {
            for (y, w) in [(-14., 36.), (0., 48.), (14., 26.)] {
                p.rect_filled(rect(-54. - w / 2., y, w, 5.), 3, t.strong);
            }
            p.rect_filled(rect(15., 0., 115., 86.), 19, lilac);
            p.text(
                point(15., 0.),
                Align2::CENTER_CENTER,
                "Aa",
                bold(43.),
                rgb("281C49"),
            );
            for pt in [
                point(-42., -43.),
                point(72., -43.),
                point(72., 43.),
                point(-42., 43.),
            ] {
                p.rect(
                    Rect::from_center_size(pt, vec2(10., 10.)),
                    3,
                    t.panel,
                    Stroke::new(2., lilac),
                    StrokeKind::Inside,
                );
            }
        }
        3 => {
            p.rect_filled(rect(9., -9., 131., 88.), 16, orange);
            p.rect(
                rect(-8., 6., 137., 94.),
                17,
                a,
                Stroke::new(3., t.panel),
                StrokeKind::Inside,
            );
            p.circle_filled(point(-37., -14.), 10., rgb("FFEAAC"));
            p.add(Shape::convex_polygon(
                vec![point(-63., 38.), point(-28., 0.), point(9., 38.)],
                ink,
                Stroke::NONE,
            ));
            p.add(Shape::convex_polygon(
                vec![point(-27., 38.), point(10., -12.), point(47., 38.)],
                rgb("25766B"),
                Stroke::NONE,
            ));
            icon(p, point(74., -35.), 24., Icon::Agent, t.strong);
        }
        4 => {
            for i in -19i32..=19 {
                let x = i as f32;
                let h = (2. + 39. * (x * 0.34).cos().abs().powi(2) + 13. * (x * 1.7).sin().abs())
                    * (1. - (x / 22.).powi(2));
                p.rect_filled(
                    rect(x * 5., 0., 3.2, h * 2.),
                    2,
                    if i < -4 { a } else { mint },
                );
            }
            p.circle_filled(point(70., 32.), 18., orange);
            icon(p, point(70., 32.), 22., Icon::Settings, rgb("322012"));
        }
        5 => {
            p.circle_filled(point(-16., -3.), 44., lilac);
            p.circle_filled(point(21., 11.), 35., orange);
            let edge = Stroke::new(2., t.strong);
            let bounds = rect(-2., -1., 129., 105.);
            p.rect_stroke(bounds, 2, edge, StrokeKind::Middle);
            for pt in [
                bounds.left_top(),
                bounds.left_bottom(),
                bounds.right_top(),
                bounds.right_bottom(),
            ] {
                p.circle(pt, 4.6, t.panel, edge);
            }
            p.circle_filled(point(53., -32.), 18., a);
            icon(p, point(53., -32.), 22., Icon::Vector, ink);
        }
        _ => {
            for i in 0..25 {
                let x = i as f32 / 12. - 1.;
                let center = point(x * 88., 66. * x * x - 29.);
                if i % 6 == 0 {
                    let tint = if i == 24 { orange } else { a };
                    p.circle(
                        center,
                        18.,
                        t.panel.lerp_to_gamma(tint, 0.27 + i as f32 * 0.03),
                        Stroke::new(1.8, tint),
                    );
                } else {
                    p.circle_filled(center, 1.9, t.strong);
                }
            }
            icon(p, point(0., 27.), 25., Icon::Play, t.strong);
        }
    }
}
