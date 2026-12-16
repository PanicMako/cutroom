//! One bundled Lucide set for every shell control.
use crate::Palette;
use egui::{
    Color32 as C, ColorImage, Id, Painter, Pos2, Rect, Shape, Stroke, TextureHandle,
    TextureOptions, Vec2, pos2, vec2,
};
include!(concat!(env!("OUT_DIR"), "/lucide.rs"));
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
    Help,
    Library,
    Keyboard,
    History,
    DockLeft,
    Grip,
    Layers,
    Cut,
    Select,
    Type,
    Zoom,
    Move,
    Crop,
    Diamond,
    Volume,
    Send,
    Undo,
    Redo,
    Download,
    Trash,
    Modules,
    Start,
    FileVideo,
    FileAudio,
    FileText,
    Complete,
    Monitor,
    Sliders,
    Left,
    Right,
    Reset,
    Upload,
    List,
    Filter,
    ZoomOut,
    Fullscreen,
    Record,
    Scan,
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
    pub fn name(self) -> &'static str {
        match self {
            Self::Studio => "panels-top-left",
            Self::Video => "film",
            Self::Motion => "spline",
            Self::Photo => "image",
            Self::Sound => "audio-lines",
            Self::Vector => "pen-tool",
            Self::Animation => "clapperboard",
            Self::Plus => "plus",
            Self::Down => "chevron-down",
            Self::Arrow => "arrow-right",
            Self::Back => "arrow-left",
            Self::Check => "check",
            Self::Close => "x",
            Self::Agent => "messages-square",
            Self::Folder => "folder-open",
            Self::File => "file",
            Self::Export => "arrow-up-from-line",
            Self::Sun => "sun",
            Self::Moon => "moon",
            Self::Panel => "panel-right",
            Self::Search => "search",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Stop => "square",
            Self::Hide => "eye-off",
            Self::Clock => "clock",
            Self::More => "ellipsis",
            Self::Lock => "lock",
            Self::Settings => "settings-2",
            Self::Comment => "message-square",
            Self::Restart => "refresh-cw",
            Self::Alert => "triangle-alert",
            Self::Menu => "menu",
            Self::Help => "circle-help",
            Self::Library => "library",
            Self::Keyboard => "keyboard",
            Self::History => "history",
            Self::DockLeft => "panel-left",
            Self::Grip => "grip-vertical",
            Self::Layers => "layers",
            Self::Cut => "scissors",
            Self::Select => "mouse-pointer-2",
            Self::Type => "type",
            Self::Zoom => "zoom-in",
            Self::Move => "move",
            Self::Crop => "crop",
            Self::Diamond => "diamond",
            Self::Volume => "volume-2",
            Self::Send => "send-horizontal",
            Self::Undo => "undo-2",
            Self::Redo => "redo-2",
            Self::Download => "download",
            Self::Trash => "trash-2",
            Self::Modules => "package",
            Self::Start => "folder-plus",
            Self::FileVideo => "file-video",
            Self::FileAudio => "file-audio",
            Self::FileText => "file-text",
            Self::Complete => "circle-check",
            Self::Monitor => "monitor",
            Self::Sliders => "sliders-horizontal",
            Self::Left => "chevron-left",
            Self::Right => "chevron-right",
            Self::Reset => "rotate-ccw",
            Self::Upload => "upload",
            Self::List => "list-video",
            Self::Filter => "list-filter",
            Self::ZoomOut => "zoom-out",
            Self::Fullscreen => "maximize-2",
            Self::Record => "video",
            Self::Scan => "scan-line",
        }
    }
}

pub fn icon(p: &Painter, center: Pos2, size: f32, what: Icon, color: C) {
    if !p
        .clip_rect()
        .intersects(Rect::from_center_size(center, Vec2::splat(size)))
    {
        return;
    }
    let scale = p.pixels_per_point();
    let px = (size * scale).round().max(1.) as usize;
    let &(side, mask) = RASTERS.iter().min_by_key(|(s, _)| s.abs_diff(px)).unwrap();
    let stride = side + 2;
    let id = Id::unique(("Lucide", side));
    let texture = p
        .ctx()
        .data(|d| d.get_temp::<TextureHandle>(id))
        .unwrap_or_else(|| {
            let image = ColorImage::new(
                GRID.map(|n| n * stride),
                mask.iter()
                    .map(|&alpha| C::from_white_alpha(alpha))
                    .collect(),
            );
            let sheet = p
                .ctx()
                .load_texture("Lucide", image, TextureOptions::LINEAR);
            p.ctx().data_mut(|d| d.insert_temp(id, sheet.clone()));
            sheet
        });
    let i = NAMES.binary_search(&what.name()).expect("licensed icon");
    let x = 1 + i % GRID[0] * stride;
    let y = 1 + i / GRID[0] * stride;
    let uv_at = |x, y| {
        pos2(
            x as f32 / (GRID[0] * stride) as f32,
            y as f32 / (GRID[1] * stride) as f32,
        )
    };
    let uv = Rect::from_min_max(uv_at(x, y), uv_at(x + side, y + side));
    let point = |n: f32| (n * scale - px as f32 * 0.5).round() / scale;
    let rect = Rect::from_min_size(
        pos2(point(center.x), point(center.y)),
        Vec2::splat(px as f32 / scale),
    );
    p.image(texture.id(), rect, uv, color);
}
#[test]
fn every_lucide_tile_has_transparent_space_and_ink_at_all_scales() {
    assert_eq!(NAMES.len(), 71);
    for &(side, pixels) in RASTERS {
        let stride = side + 2;
        for (i, name) in NAMES.iter().enumerate() {
            let start = (i / GRID[0] * GRID[0] * stride + i % GRID[0]) * stride;
            let rows = (0..stride).map(|y| {
                let x = start + y * stride * GRID[0];
                &pixels[x..x + stride]
            });
            assert!(rows.clone().all(|r| r[0] == 0 && r[stride - 1] == 0));
            assert!(rows.flatten().any(|&a| a > 160), "{name} at {side}");
        }
    }
}
