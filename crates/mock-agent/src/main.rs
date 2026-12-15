const SCRIPT: [&str; 3] = ["index.scan", "project.plan", "render.export"];
fn main() {
    eprintln!(
        "The scripted agent needs an ACP session to run {} tools.",
        SCRIPT.len()
    );
    std::process::exit(1);
}
#[test]
fn order_respects_data_dependencies() {
    assert_eq!(SCRIPT.first(), Some(&"index.scan"));
    assert_eq!(SCRIPT.last(), Some(&"render.export"));
}
