//! Render scheduling. Each encoder also has its own worker pool.
pub fn concurrency(cores: usize) -> usize {
    (cores / 4).clamp(1, 4)
}
#[test]
fn reserves_cpu_for_interactive_work() {
    assert_eq!(concurrency(1), 1);
    assert_eq!(concurrency(12), 3);
    assert_eq!(concurrency(64), 4);
}

pub mod artwork;
mod assets;
mod delivery;
pub mod edition;
mod film;
pub mod framing;
pub mod grade;
mod graphics;
mod mix;
pub mod publish;
pub mod publishing;
mod queue;
pub mod screen;
mod subtitles;
pub use assets::{import, import_with_speech, record_outputs, stage};
pub use delivery::{
    MediaPack, Output, Report, current, export, previews, refresh_preview, render_one, thumbnails,
};
pub use film::frame;
pub use photo::{CoverChoice, cover_headline};
pub use queue::{Control, Event, Queue};
pub use subtitles::{srt, vtt};
mod photo;
