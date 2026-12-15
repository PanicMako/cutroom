//! Non-destructive local media analysis.
use std::path::Path;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaKind {
    Video,
    Image,
    Audio,
}
pub fn kind(path: &Path) -> Option<MediaKind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" | "mov" | "mkv" | "m4v" | "webm" | "avi" | "mxf" => Some(MediaKind::Video),
        "jpg" | "jpeg" | "png" | "webp" | "tif" | "tiff" | "heic" => Some(MediaKind::Image),
        "wav" | "mp3" | "aiff" | "flac" | "m4a" | "ogg" | "aac" => Some(MediaKind::Audio),
        _ => None,
    }
}
#[test]
fn recognizes_media_but_excludes_sidecars() {
    assert_eq!(kind(Path::new("take.MOV")), Some(MediaKind::Video));
    assert_eq!(kind(Path::new("take.mov.srt")), None);
    assert_eq!(kind(Path::new("take.MOV.bak")), None);
}
