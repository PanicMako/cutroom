//! Functional labels shared by the workspace and the module store.
pub const PERSONAS: [&str; 7] = [
    "Studio",
    "Video",
    "Motion",
    "Photo",
    "Sound",
    "Vector",
    "Animation",
];
pub const STEPS: [&str; 5] = ["Drop", "Brief", "Versions", "Review", "Export"];
#[test]
fn labels_fit_the_shortcut_range_and_are_unique() {
    let mut seen = std::collections::HashSet::new();
    assert!(PERSONAS.len() <= 9 && PERSONAS.iter().all(|name| seen.insert(name)));
    assert_eq!(STEPS.last(), Some(&"Export"));
}

mod glyph;
mod theme;
mod toolbar;
mod widgets;
pub use glyph::{Icon, icon, mark};
pub use theme::*;
pub use widgets::*;

pub use toolbar::*;
