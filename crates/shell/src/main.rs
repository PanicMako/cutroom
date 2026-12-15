fn title(persona: &str) -> String {
    format!("{} · {persona}", project::BRAND.name)
}
fn main() {
    println!("{}", title(ui_kit::PERSONAS[0]));
}
#[test]
fn title_tracks_current_persona() {
    assert!(title("Studio").contains(&project::BRAND.name));
    assert_ne!(title("Video"), title("Photo"));
}
