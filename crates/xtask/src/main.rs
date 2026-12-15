mod embed;
mod fixtures;
mod ui;
mod verify;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
#[derive(Parser)]
struct Args {
    #[command(subcommand)]
    task: Task,
}
#[derive(Subcommand)]
enum Task {
    MakeFixtures,
    VerifyOutputs { dir: PathBuf },
    UiSmoke,
    EmbedCheck,
    ModuleE2e,
    E2eFull,
    CiLocal,
}
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace location")
}
fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    std::env::set_current_dir(root())?;
    match args.task {
        Task::MakeFixtures => fixtures::build(),
        Task::UiSmoke => ui::smoke(),
        Task::EmbedCheck => embed::check(),
        Task::VerifyOutputs { dir } => verify::verify(&dir),
        _ => anyhow::bail!("This task is still in development. Check the progress log."),
    }
}
#[test]
fn justfile_uses_known_tasks() {
    let file = std::fs::read_to_string(root().join("justfile")).unwrap();
    let mut count = 0;
    for line in file
        .lines()
        .filter_map(|line| line.split_once(" -p xtask -- ").map(|(_, argv)| argv))
    {
        Args::try_parse_from(std::iter::once("xtask").chain(line.split_whitespace())).unwrap();
        count += 1;
    }
    assert!(count >= 7);
}
