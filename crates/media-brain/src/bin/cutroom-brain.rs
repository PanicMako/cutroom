//! Start a project daemon, or run one resumable indexing job and exit.
use clap::Parser;
use media_brain::{Index, Options, service};
use std::path::PathBuf;
#[derive(Parser)]
struct Args {
    #[arg(long)]
    project: PathBuf,
    #[arg(long = "in", required_unless_present = "socket")]
    input: Option<PathBuf>,
    #[arg(long)]
    socket: Option<String>,
    #[arg(long, default_value = "base.en")]
    model: String,
    #[arg(long)]
    semantic: bool,
}
fn run(args: Args) -> anyhow::Result<()> {
    let mut index = Index::open(&args.project)?;
    if let Some(input) = args.input {
        index.scan(
            &input,
            &Options {
                model: args.model,
                semantic: args.semantic,
                ..Default::default()
            },
            |p| {
                if let Ok(line) = serde_json::to_string(&p) {
                    println!("{line}")
                }
            },
        )?;
    }
    if let Some(address) = args.socket {
        service::listen(&args.project, &address)?;
    }
    Ok(())
}
fn main() {
    if run(Args::parse()).is_err() {
        eprintln!(
            "Indexing stopped. Check the source files, speech model, FFmpeg and available disk space. Retry to resume."
        );
        std::process::exit(1);
    }
}
