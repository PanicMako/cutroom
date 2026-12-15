use crate::Palette;
use egui::{Color32 as C, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, vec2};
pub fn mark(p: &Painter, r: Rect, t: Palette) {
    p.rect_filled(r, (r.width() / 4.) as u8, t.accent);
    for points in [
        &[(14., 15.), (51., 15.), (39., 29.), (14., 29.)],
        &[(14., 35.), (32., 35.), (20., 49.), (14., 49.)],
        &[(39., 35.), (50., 35.), (50., 49.), (27., 49.)],
    ] {
        p.add(Shape::convex_polygon(
            points
                .iter()
                .map(|&(x, y)| r.min + vec2(x - 2., y - 2.) * r.width() / 60.)
                .collect(),
            t.ink,
            Stroke::NONE,
        ));
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Studio,
    Video,
    Motion,
    Photo,
    Sound,
    Vector,
    Animation,
    Plus,
    Down,
    Arrow,
    Back,
    Check,
    Close,
    Agent,
    Folder,
    File,
    Export,
    Sun,
    Moon,
    Panel,
    Search,
    Play,
    Pause,
    Stop,
    Hide,
    Clock,
    More,
    Lock,
    Settings,
    Comment,
    Restart,
    Alert,
    Menu,
}
impl Icon {
    pub fn persona(n: usize) -> Self {
        [
            Self::Studio,
            Self::Video,
            Self::Motion,
            Self::Photo,
            Self::Sound,
            Self::Vector,
            Self::Animation,
        ][n]
    }
}
pub fn icon(p: &Painter, center: Pos2, size: f32, what: Icon, color: C) {
    let s = size / 24.;
    let pt = |x: f32, y: f32| center + vec2(x - 12., y - 12.) * s;
    let stroke = Stroke::new((s * 1.85).max(1.2), color);
    let line = |xy: &[(f32, f32)]| {
        p.add(Shape::line(
            xy.iter().map(|&(x, y)| pt(x, y)).collect(),
            stroke,
        ));
    };
    let dot = |x, y, r| {
        p.circle_filled(pt(x, y), s * r, color);
    };
    let circle = |x, y, r| {
        p.circle_stroke(pt(x, y), s * r, stroke);
    };
    let rect = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(pt(x, y), vec2(w, h) * s),
            2,
            stroke,
            StrokeKind::Middle,
        );
    };
    let triangle = |x: f32, y: f32, d: f32| {
        p.add(Shape::convex_polygon(
            vec![pt(x, y - d), pt(x + d * 1.55, y), pt(x, y + d)],
            color,
            Stroke::NONE,
        ));
    };
    use Icon::*;
    match what {
        Studio => {
            for x in [3., 14.] {
                for y in [3., 14.] {
                    rect(x, y, 7., 7.);
                }
            }
        }
        Video => {
            rect(2., 5., 20., 14.);
            triangle(10., 12., 3.6);
        }
        Motion => {
            line(&[(2., 12.), (8., 12.)]);
            line(&[(4., 7.), (10., 7.)]);
            line(&[(4., 17.), (10., 17.)]);
            line(&[(10., 12.), (16., 5.), (22., 12.), (16., 19.), (10., 12.)]);
        }
        Photo => {
            rect(3., 3., 18., 18.);
            circle(8., 8., 1.5);
            line(&[(3., 18.), (9., 12.), (13., 16.), (17., 10.), (21., 14.)]);
        }
        Sound => {
            for (x, r) in [(3., 3.), (7.5, 7.), (12., 10.), (16.5, 5.), (21., 2.)] {
                line(&[(x, 12. - r), (x, 12. + r)]);
            }
        }
        Vector => {
            line(&[
                (3., 3.),
                (16., 6.),
                (21., 16.),
                (15., 21.),
                (6., 16.),
                (3., 3.),
                (10., 10.),
            ]);
            circle(12., 12., 2.5);
        }
        Animation => {
            circle(8., 12., 6.);
            circle(16., 12., 6.);
        }
        Plus => {
            line(&[(4., 12.), (20., 12.)]);
            line(&[(12., 4.), (12., 20.)]);
        }
        Down => line(&[(6., 9.), (12., 15.), (18., 9.)]),
        Arrow => {
            line(&[(3., 12.), (21., 12.)]);
            line(&[(14., 5.), (21., 12.), (14., 19.)]);
        }
        Back => line(&[(15., 5.), (8., 12.), (15., 19.)]),
        Check => line(&[(3., 12.), (9., 18.), (21., 5.)]),
        Close => {
            line(&[(5., 5.), (19., 19.)]);
            line(&[(5., 19.), (19., 5.)]);
        }
        Agent => {
            line(&[
                (10., 2.),
                (12.6, 9.4),
                (20., 12.),
                (12.6, 14.6),
                (10., 22.),
                (7.4, 14.6),
                (0., 12.),
                (7.4, 9.4),
                (10., 2.),
            ]);
            line(&[(19., 1.), (19., 7.)]);
            line(&[(16., 4.), (22., 4.)]);
        }
        Folder => line(&[
            (2., 6.),
            (2., 20.),
            (22., 20.),
            (22., 7.),
            (11., 7.),
            (9., 4.),
            (2., 4.),
            (2., 7.),
        ]),
        File => {
            line(&[
                (5., 2.),
                (15., 2.),
                (20., 7.),
                (20., 22.),
                (5., 22.),
                (5., 2.),
            ]);
            line(&[(9., 14.), (16., 14.)]);
            line(&[(12.5, 10.5), (12.5, 17.5)]);
        }
        Export => {
            line(&[(3., 14.), (3., 20.), (21., 20.), (21., 14.)]);
            line(&[(12., 15.), (12., 2.)]);
            line(&[(6., 8.), (12., 2.), (18., 8.)]);
        }
        Settings => {
            for (x, y) in [(9., 5.), (16., 12.), (8., 19.)] {
                line(&[(2., y), (x - 3., y)]);
                line(&[(x + 3., y), (22., y)]);
                circle(x, y, 2.7);
            }
        }
        Sun => {
            circle(12., 12., 5.);
            for i in 0..8 {
                let v = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([center + v * s * 8., center + v * s * 11.], stroke);
            }
        }
        Moon => {
            let mut pts = vec![];
            for i in 0..=15 {
                let a = (-95. + i as f32 * 18.).to_radians();
                pts.push(center + egui::Vec2::angled(a) * 8.5 * s);
            }
            p.add(Shape::line(pts, stroke));
            line(&[(11., 3.5), (6., 8.), (5., 12.), (7., 17.), (12., 20.5)]);
        }
        Panel => {
            rect(2., 4., 20., 16.);
            line(&[(15., 4.), (15., 20.)]);
        }
        Search => {
            circle(10., 10., 7.);
            line(&[(15., 15.), (22., 22.)]);
        }
        Play => triangle(6., 12., 8.),
        Pause => {
            for x in [7., 15.] {
                p.rect_filled(Rect::from_min_size(pt(x, 5.), vec2(3., 14.) * s), 1, color);
            }
        }
        Stop => {
            p.rect_filled(Rect::from_center_size(center, vec2(13., 13.) * s), 2, color);
        }
        Hide => {
            line(&[
                (2., 12.),
                (6., 7.),
                (12., 5.),
                (18., 7.),
                (22., 12.),
                (18., 17.),
                (12., 19.),
                (6., 17.),
                (2., 12.),
            ]);
            circle(12., 12., 3.);
            line(&[(3., 3.), (21., 21.)]);
        }
        Clock => {
            circle(12., 12., 9.);
            line(&[(12., 6.), (12., 12.), (16., 14.)]);
        }
        More => {
            for x in [5., 12., 19.] {
                dot(x, 12., 1.6);
            }
        }
        Lock => {
            rect(4., 10., 16., 11.);
            line(&[
                (8., 10.),
                (8., 6.),
                (10., 3.),
                (14., 3.),
                (16., 6.),
                (16., 10.),
            ]);
            dot(12., 15., 1.4);
        }
        Comment => {
            line(&[
                (3., 3.),
                (21., 3.),
                (21., 17.),
                (11., 17.),
                (5., 21.),
                (5., 17.),
                (3., 17.),
                (3., 3.),
            ]);
        }
        Restart => {
            line(&[(3., 4.), (3., 10.), (9., 10.)]);
            circle(12., 12., 8.);
        }
        Alert => {
            circle(12., 12., 9.);
            line(&[(12., 6.), (12., 13.)]);
            dot(12., 17., 1.);
        }
        Menu => {
            for y in [6., 12., 18.] {
                line(&[(3., y), (21., y)]);
            }
        }
    }
}
