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
mod workflow;
pub use glyph::{Icon, icon, mark};
pub use theme::*;
pub use widgets::*;
pub use workflow::*;

pub use toolbar::*;

/// Rasterized from the configured SVG at build time, shared by installers and the window.
pub const DEMO_STRIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/launch-strip.rgba"));
pub const APP_ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app-icon.png"));
pub const WINDOW_ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/window-icon.png"));

#[test]
fn native_accessibility_tree_identifies_both_groups_and_compact_actions() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    fonts(&ctx);
    let t = Palette::new(false);
    t.apply(&ctx);
    let mut output = ctx.run_ui(Default::default(), |ui| {
        toolbar(ui, t, &[0, 1, 2, 3, 4, 5, 6], 1, [false; 7], 805.);
        workflow(ui, t, 0, [Stage::Ready; 5], |_, _| {});
        glyph(ui, t, Icon::Settings, "Appearance");
        named_button(ui, t, "", Some(Icon::Agent), Kind::Ghost, "Choose an agent");
        painted_label(
            ui,
            egui::pos2(10., 200.),
            egui::Align2::LEFT_TOP,
            "Start an edit",
            bold(20.),
            t.text,
        );
    });
    output.textures_delta.clear();
    let tree = output.platform_output.accesskit_update.unwrap();
    let buttons: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == egui::Role::Button)
        .map(|(_, n)| (n.label().unwrap(), n))
        .collect();
    let names = buttons.iter().map(|&(name, _)| name).collect::<Vec<_>>();
    let selected = |label: &str| {
        let node = buttons.iter().find(|(name, _)| *name == label).unwrap().1;
        assert!(node.supports_action(egui::accesskit::Action::Click));
        node.toggled()
    };
    assert!(names.iter().all(|s| !s.trim().is_empty()));
    for label in PERSONAS
        .into_iter()
        .chain(["Manage modules", "Appearance", "Choose an agent"])
    {
        assert!(names.contains(&label), "No button for {label}");
    }
    for (index, title) in STEPS.iter().enumerate() {
        let label = format!("Step {} of 5 · {title}", index + 1);
        assert!(names.contains(&label.as_str()));
        assert_eq!(selected(&label), Some((index == 0).into()));
    }
    for (index, name) in PERSONAS.into_iter().enumerate() {
        assert_eq!(selected(name), Some((index == 1).into()));
    }
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.role() == egui::Role::Label
                && node.value() == Some("Start an edit"))
    );
    assert_ne!(selected("Studio"), selected("Video"));
}
