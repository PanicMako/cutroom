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
/// A lexical check suitable for plans and dialogs. Also check the resolved
/// location on a worker before copying a user-selected file into a project.
pub fn reference_path(path: &Path) -> bool {
    path.components().any(|part| {
        ["style-ref", "style-refs", "style-references"]
            .iter()
            .any(|name| part.as_os_str().eq_ignore_ascii_case(name))
    })
}
pub fn can_import(path: &Path) -> bool {
    !reference_path(path) && path.canonicalize().is_ok_and(|p| !reference_path(&p))
}
#[test]
fn recognizes_media_but_excludes_sidecars() {
    assert_eq!(kind(Path::new("take.MOV")), Some(MediaKind::Video));
    assert_eq!(kind(Path::new("take.mov.srt")), None);
    assert_eq!(kind(Path::new("take.MOV.bak")), None);
}

mod audio;
mod probe;
mod speech;
pub use audio::{Audio, Span, analyze_audio};
pub use probe::{Probe, probe};
pub use speech::{Speech, SpeechUnavailable, Transcriber, Word, read_srt};
mod visual;
pub use visual::{Keyframe, Point, Visual, analyze_visual};
mod library;
pub use library::{Bin, Library, Line, Match, Media, hash, word_character};
mod index;
pub use index::{Hit, Index, Options, Progress, reference_sources, sources};
pub mod service;
