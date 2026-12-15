mod bundle;
mod edits;
mod embed;
mod fixtures;
mod full;
mod module_e2e;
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
    VerifyOutputs {
        dir: PathBuf,
    },
    UiSmoke,
    EmbedCheck,
    ModuleE2e,
    #[command(hide = true)]
    ModuleProbe {
        #[arg(long)]
        enabled: bool,
        #[arg(long)]
        defaults: Option<PathBuf>,
    },
    ModuleFeed {
        #[arg(long, default_value = "dist/modules")]
        out: PathBuf,
        /// Create the initial checkout-only catalog using a throwaway keypair.
        #[arg(long)]
        initialize: bool,
    },
    E2eFull,
    EditCheck,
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
        Task::ModuleFeed { out, initialize } => bundle::local_feed(out, initialize),
        Task::ModuleE2e => module_e2e::check(),
        Task::ModuleProbe {
            enabled,
            defaults: Some(out),
        } if !enabled => module_e2e::defaults(&out),
        Task::ModuleProbe { enabled, .. } => module_e2e::probe(enabled),
        Task::MakeFixtures => fixtures::build(),
        Task::E2eFull => full::exercise(),
        Task::EditCheck => edits::check(),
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
