//! The fixture shoot. All geometry, characters and UI here are original.
use super::{FPS, H, W};
use fontdue::{Font, FontSettings};
use std::{f32::consts::TAU, sync::LazyLock};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};

const INK: u32 = 0x182944;
const PAPER: u32 = 0xfff8e8;
const MELON: u32 = 0xf87849;
const SUN: u32 = 0xffc949;
const GREEN: u32 = 0x14765e;
const MINT: u32 = 0xa5ebbd;
const CREAM: u32 = 0xffe7c8;
const LILAC: u32 = 0xbba1f7;
const WHITE: u32 = 0xffffff;
static FONT: LazyLock<Font> = LazyLock::new(|| {
    Font::from_bytes(epaint_default_fonts::UBUNTU_LIGHT, FontSettings::default()).unwrap()
});
fn rgb(n: u32) -> Color {
    Color::from_rgba8((n >> 16) as u8, (n >> 8) as u8, n as u8, 255)
}
fn paint(n: u32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(rgb(n));
    p
}

#[derive(Clone)]
struct Canvas(Pixmap);
impl Canvas {
    fn solid(color: u32) -> Self {
        let mut p = Pixmap::new(W, H).unwrap();
        p.fill(rgb(color));
        Self(p)
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: u32) {
        if let Some(r) = Rect::from_xywh(x, y, w, h) {
            self.0.fill_rect(r, &paint(c), Transform::identity(), None)
        }
    }
    fn disc(&mut self, x: f32, y: f32, r: f32, c: u32) {
        self.ellipse(x, y, r, r, c)
    }
    fn ellipse(&mut self, x: f32, y: f32, rx: f32, ry: f32, c: u32) {
        let mut path = PathBuilder::new();
        path.push_oval(Rect::from_xywh(x - rx, y - ry, rx * 2., ry * 2.).unwrap());
        self.fill(path, c)
    }
    fn fill(&mut self, path: PathBuilder, c: u32) {
        self.0.fill_path(
            &path.finish().unwrap(),
            &paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    fn polygon(&mut self, pts: &[(f32, f32)], c: u32) {
        let mut p = PathBuilder::new();
        p.move_to(pts[0].0, pts[0].1);
        for &(x, y) in &pts[1..] {
            p.line_to(x, y);
        }
        p.close();
        self.fill(p, c);
    }
    fn pill(&mut self, x: f32, y: f32, w: f32, h: f32, c: u32) {
        let r = h / 2.;
        self.rect(x + r, y, w - h, h, c);
        self.disc(x + r, y + r, r, c);
        self.disc(x + w - r, y + r, r, c);
    }
    fn text(&mut self, x: i32, y: i32, size: f32, txt: &str, c: u32) {
        let mut x = x as f32;
        let w = self.0.width() as i32;
        let h = self.0.height() as i32;
        let data = self.0.data_mut();
        let color = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
        for ch in txt.chars() {
            let (m, glyph) = FONT.rasterize(ch, size);
            for (i, &v) in glyph.iter().enumerate() {
                if v == 0 {
                    continue;
                }
                let px = x.round() as i32 + m.xmin + (i % m.width) as i32;
                let py = y - m.ymin - m.height as i32 + (i / m.width) as i32;
                if px < 0 || py < 0 || px >= w || py >= h {
                    continue;
                }
                let off = ((py * w + px) * 4) as usize;
                for j in 0..3 {
                    data[off + j] = ((data[off + j] as u16 * (255 - v as u16)
                        + color[j] as u16 * v as u16)
                        / 255) as u8;
                }
            }
            x += m.advance_width;
        }
    }
    fn mark(&mut self, x: f32, y: f32, r: f32, base: u32, sun: u32) {
        self.disc(x, y, r, base);
        self.disc(x, y + r * 0.12, r * 0.61, sun);
        self.rect(x - r * 0.72, y + r * 0.08, r * 1.44, r * 0.56, base);
        for i in 0..3 {
            self.pill(
                x - r * (0.62 - 0.1 * i as f32),
                y + r * (0.19 + i as f32 * 0.16),
                r * (1.24 - 0.2 * i as f32),
                0.085 * r,
                sun,
            )
        }
    }
}
pub fn logo() -> Pixmap {
    let mut c = Canvas(Pixmap::new(160, 160).unwrap());
    c.mark(80., 80., 75., INK, SUN);
    c.0
}

fn studio(blue: bool) -> Canvas {
    let (wall, light) = if blue {
        (0x526ab7, 0xa7cef8)
    } else {
        (0xf8a570, 0xffda95)
    };
    let mut c = Canvas::solid(wall);
    c.disc(420., 228., 221., light);
    c.rect(36., -36., 155., 243., INK);
    c.rect(44., 0., 139., 199., if blue { LILAC } else { PAPER });
    c.disc(113., 95., 53., if blue { MELON } else { SUN });
    c.polygon(
        &[
            (44., 158.),
            (106., 87.),
            (183., 169.),
            (183., 199.),
            (44., 199.),
        ],
        GREEN,
    );
    c.polygon(&[(44., 184.), (183., 133.), (183., 199.), (44., 199.)], INK);
    c.rect(510., 0., 3., 78., INK);
    c.disc(512., 96., 25., PAPER);
    c.polygon(&[(478., 97.), (503., 64.), (521., 64.), (546., 97.)], INK);
    c.rect(0., 297., 640., 63., 0x973e30);
    c.rect(0., 297., 640., 7., INK);
    for i in 0..6 {
        c.rect(
            39. + i as f32 * 19.,
            234. + (i % 3) as f32 * 12.,
            17.,
            63. - (i % 3) as f32 * 12.,
            [PAPER, MELON, GREEN][i % 3],
        );
        c.rect(43. + i as f32 * 19., 278., 9., 3., INK);
    }
    c.rect(442., 237., 198., 7., INK);
    c.mark(490., 209., 28., INK, SUN);
    for (x, y, rx, ry) in [
        (576., 166., 17., 32.),
        (542., 196., 24., 9.),
        (598., 187., 23., 9.),
    ] {
        c.ellipse(x, y, rx, ry, GREEN);
        c.polygon(
            &[(570., 228.), (573., 228.), (x + 1., y), (x - 1., y)],
            GREEN,
        );
    }
    c.polygon(
        &[(545., 208.), (600., 208.), (593., 237.), (552., 237.)],
        PAPER,
    );
    c
}

fn presenter(c: &mut Canvas, t: f32, blue: bool) {
    let x = if blue { 367. } else { 304. } + 3. * (t * 1.6).sin();
    let y = 153. + 3. * (t * 3.).cos();
    let skin = 0xcd784e;
    let shade = 0x9e473a;
    let shirt = if blue { SUN } else { GREEN };
    c.ellipse(x + 1., y + 16., 98., 118., 0x342838);
    c.ellipse(x, 359., 137., 118., shirt);
    c.rect(x - 28., y + 40., 56., 68., skin);
    c.ellipse(x, y + 104., 28., 18., skin);
    c.ellipse(x, y + 72., 28., 24., shade);
    for sign in [-1., 1.] {
        c.ellipse(x + sign * 74., y + 7., 13., 20., skin);
        c.disc(x + sign * 76., y + 25., 6., SUN);
    }
    c.ellipse(x, y, 73., 86., skin);
    for i in 0..7 {
        let a = (i as f32 - 3.) * 0.38;
        c.disc(
            x + 70. * a.sin(),
            y - 86. * a.cos(),
            27. + ((i * 7) % 11) as f32,
            0x342838,
        );
    }
    let blink = if (t + 0.5) % 2.3 < 0.09 { 1. } else { 8. };
    for sign in [-1., 1.] {
        let eye = x + sign * 32.;
        c.disc(eye, y, 26., INK);
        c.disc(eye, y, 22., 0xeb9365);
        c.ellipse(eye, y, 11., blink, PAPER);
        c.ellipse(eye + 1., y, 5., blink, INK);
        c.pill(eye - 11., y - 16., 23., 4., INK);
    }
    c.rect(x - 8., y - 3., 16., 5., INK);
    c.polygon(
        &[(x + 1., y + 6.), (x - 9., y + 27.), (x + 6., y + 27.)],
        shade,
    );
    let mouth = if t % 3. > 2.35 {
        3.
    } else {
        4. + 7. * (t * 15.).sin().abs()
    };
    c.ellipse(x, y + 46., 19., mouth, 0x602f3b);
    c.pill(x - 13., y + 43., 26., 4., PAPER);
    c.polygon(
        &[(x - 55., 248.), (x - 29., 241.), (x, 278.), (x - 48., 291.)],
        PAPER,
    );
    c.polygon(
        &[(x + 55., 248.), (x + 29., 241.), (x, 278.), (x + 48., 291.)],
        PAPER,
    );
    c.mark(x + 65., 325., 20., INK, SUN);
    c.disc(x, 305., 4., INK);
    c.disc(x, 336., 4., INK);
}

fn screen(second: bool) -> Canvas {
    let mut c = Canvas::solid(if second { 0xcde7e0 } else { 0xf1efe9 });
    c.rect(0., 0., 140., 360., INK);
    c.mark(28., 29., 15., SUN, INK);
    c.text(49, 35, 19., "Daylight", WHITE);
    for (i, label) in ["Today", "My week", "Calendar", "Team", "Archive"]
        .iter()
        .enumerate()
    {
        let y = 72 + i as i32 * 31;
        if i == if second { 2 } else { 0 } {
            c.pill(10., (y - 17) as f32, 120., 24., 0x40516d);
        }
        c.disc(26., (y - 5) as f32, 5., [SUN, MELON, MINT, LILAC, WHITE][i]);
        c.text(40, y, 13., label, PAPER);
    }
    c.rect(0., 292., 140., 1., 0x526487);
    c.disc(25., 324., 12., LILAC);
    c.text(44, 329, 13., "Alex Torres", PAPER);
    c.text(
        167,
        40,
        24.,
        if second {
            "Wednesday"
        } else {
            "Good morning, Alex"
        },
        INK,
    );
    c.pill(509., 17., 108., 30., GREEN);
    c.text(525, 37, 13., "+ Add task", WHITE);
    c.rect(166., 62., 452., 2., 0xd6d8d4);
    for (i, title) in [
        "Design review",
        "Deep work",
        "Product demo",
        "Walk outside",
        "Team notes",
    ]
    .iter()
    .enumerate()
    {
        let y = 78 + i as i32 * 50;
        c.rect(
            167.,
            y as f32,
            450.,
            43.,
            if second {
                [CREAM, MINT, 0xe0d7ff, 0xffefa8, WHITE][i]
            } else {
                WHITE
            },
        );
        c.rect(167., y as f32, 5., 43., [MELON, GREEN, LILAC, SUN, INK][i]);
        c.ellipse(194., (y + 21) as f32, 8., 8., INK);
        c.disc(194., (y + 21) as f32, 6.5, WHITE);
        c.text(215, y + 26, 15., title, INK);
        c.pill(
            412.,
            (y + 10) as f32,
            72.,
            22.,
            if i % 2 == 0 { CREAM } else { MINT },
        );
        c.text(
            426,
            y + 25,
            11.,
            if i % 2 == 0 { "Project" } else { "Personal" },
            INK,
        );
        c.text(528, y + 26, 14., &format!("{}:00", 9 + i * 2), INK);
        for n in 0..3 {
            c.disc(599., (y + 16 + n * 5) as f32, 1.5, INK);
        }
    }
    c
}
fn interaction(c: &mut Canvas, t: f32, second: bool) {
    let mut pos = (455., 320.);
    for (at, idx) in [
        (1.5, if second { 1 } else { 0 }),
        (4., if second { 3 } else { 2 }),
    ] {
        let target = (194., 99. + 50. * idx as f32);
        let k = ((t - at + 1.2) / 1.2_f32).clamp(0., 1.);
        let k = k * k * (3. - 2. * k);
        pos = (
            pos.0 + (target.0 - pos.0) * k + (k * TAU / 2.).sin() * 41.,
            pos.1 + (target.1 - pos.1) * k,
        );
        if t >= at {
            c.disc(target.0, target.1, 9., GREEN);
            c.disc(target.0, target.1, 3., PAPER);
            if t < at + 0.25 {
                let r = 15. + (t - at) * 80.;
                for i in 0..28 {
                    let a = TAU * i as f32 / 28.;
                    c.disc(target.0 + a.cos() * r, target.1 + a.sin() * r, 2.1, MELON)
                }
            }
        }
    }
    let (x, y) = pos;
    for (k, col) in [(1.3, WHITE), (1., 0x101015)] {
        c.polygon(
            &[
                (x, y),
                (x + 3. * k, y + 24. * k),
                (x + 8. * k, y + 18. * k),
                (x + 13. * k, y + 27. * k),
                (x + 17. * k, y + 25. * k),
                (x + 12. * k, y + 16. * k),
                (x + 21. * k, y + 16. * k),
            ],
            col,
        )
    }
}

fn broll(name: &str, t: f32) -> Canvas {
    match name {
        "sunrise" => {
            let mut c = Canvas::solid(CREAM);
            c.disc(320., 218. - t * 20., 105., MELON);
            for (x, y) in [(120., 83.), (422., 127.), (27., 143.)] {
                c.pill(x + t * 15., y, 124., 14., PAPER);
                c.pill(x + 20. + t * 15., y - 9., 70., 16., PAPER);
            }
            c.rect(0., 210., 640., 150., INK);
            for i in 0..11 {
                let len = 210. - i as f32 * 13.;
                c.pill(
                    320. - len * 0.5 + (t * 2. + i as f32 * 3.).sin() * 17.,
                    216. + i as f32 * 13.,
                    len,
                    5.,
                    SUN,
                )
            }
            c.polygon(&[(0., 110.), (282. - t * 12., 297.), (0., 392.)], GREEN);
            c.polygon(&[(640., 125.), (420. + t * 10., 309.), (640., 361.)], MELON);
            c
        }
        "calendar" => {
            let mut c = Canvas::solid(LILAC);
            c.rect(157., 65., 358., 255., INK);
            c.rect(142., 50., 358., 255., PAPER);
            c.rect(142., 50., 358., 61., MELON);
            c.text(169, 90, 27., "This week", INK);
            for i in 0..7 {
                c.pill(174. + i as f32 * 46., 35., 12., 30., INK);
                for j in 0..4 {
                    let (x, y) = (181 + i * 46, 142 + j * 43);
                    if f32::abs(t * 6. - (i + j * 7) as f32) < 0.6 {
                        c.disc(x as f32, y as f32, 20., SUN)
                    }
                    c.text(x - 9, y + 6, 16., &(1 + i + 7 * j).to_string(), INK);
                }
            }
            c
        }
        "orbit" => {
            let mut c = Canvas::solid(INK);
            for i in 0..4 {
                let radius = 110. + 23. * i as f32;
                c.ellipse(320., 180., radius * 1.51, radius, 0x405675);
                c.ellipse(320., 180., radius * 1.51 - 2., radius - 2., INK);
            }
            c.mark(320., 180., 90., SUN, INK);
            for i in 0..7 {
                let a = i as f32 * 1.33 + t * (0.5 + i as f32 * 0.05);
                let r = 110. + 23. * (i % 4) as f32;
                c.disc(
                    320. + 1.51 * r * a.cos(),
                    180. + r * a.sin(),
                    9. + i as f32,
                    [MELON, LILAC, MINT, PAPER][i % 4],
                );
            }
            c
        }
        _ => {
            let mut c = Canvas::solid(GREEN);
            c.disc(320., 180., 149., INK);
            c.disc(320., 180., 140., MINT);
            for i in 0..60 {
                let a = i as f32 * TAU / 60.;
                c.disc(
                    320. + a.cos() * 120.,
                    180. + a.sin() * 120.,
                    if i % 5 == 0 { 5. } else { 2. },
                    INK,
                )
            }
            let a = t * 1.45;
            let (x, y) = (a.sin() * 100., -a.cos() * 100.);
            c.polygon(
                &[
                    (320. + y * 0.075, 180. - x * 0.075),
                    (320. + x, 180. + y),
                    (320. - y * 0.075, 180. + x * 0.075),
                ],
                MELON,
            );
            c.disc(320., 180., 12., INK);
            c.text(282, 245, 17., "FOCUS", INK);
            c
        }
    }
}

pub struct Scene<'a> {
    name: &'a str,
    background: Option<Canvas>,
}
impl<'a> Scene<'a> {
    pub fn new(name: &'a str) -> Self {
        let background = match name {
            "board" | "schedule" => Some(screen(name == "schedule")),
            "intro" | "intro-alt" | "demo" => Some(studio(name == "demo")),
            _ => None,
        };
        Self { name, background }
    }
    pub fn frame(&mut self, frame: u32) -> Pixmap {
        let t = frame as f32 / FPS as f32;
        if let Some(bg) = &self.background {
            let mut c = bg.clone();
            if matches!(self.name, "board" | "schedule") {
                interaction(&mut c, t, self.name == "schedule");
            } else {
                presenter(&mut c, t, self.name == "demo");
            }
            if self.name == "intro-alt" {
                // Opposing translations of the entire frame simulate a handheld take.
                let mut shifted = Canvas::solid(0xf8a570);
                let idx = (frame as usize / 2) % 8;
                shifted.0.draw_pixmap(
                    [0, -16, 10, -9, 14, -6, 12, -13][idx],
                    [6, -8, 9, -5, 0, 8, -8, 7][idx],
                    c.0.as_ref(),
                    &Default::default(),
                    Transform::identity(),
                    None,
                );
                return shifted.0;
            }
            return c.0;
        }
        if self.name.starts_with("style-ref/") {
            let fast = self.name.ends_with("fast");
            let interval = if fast { 18 } else { 72 };
            let idx = (frame / interval) as usize;
            let palette = if fast {
                [0x10224d, 0xff7042, 0x112819, 0xffdc58]
            } else {
                [0xefddb5, 0x284462, 0xc87c5b, 0xd0dac2]
            };
            let mut c = Canvas::solid(palette[idx % 4]);
            let x = 320. + (t * 1.5).sin() * 45.;
            let radius = 90. + (frame % interval) as f32 * if fast { 2.1 } else { 0.25 };
            c.mark(
                x,
                158.,
                radius,
                palette[(idx + 1) % 4],
                palette[(idx + 2) % 4],
            );
            if fast {
                c.pill(185., 261., 270., 57., INK);
                c.text(
                    212,
                    299,
                    29.,
                    ["YOUR DAY", "YOUR TIME", "FOCUS NOW"][idx % 3],
                    WHITE,
                );
            }
            return c.0;
        }
        broll(self.name, t).0
    }
}
