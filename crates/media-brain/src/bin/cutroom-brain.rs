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
    /// Local Whisper model name or path. Use sidecars to read only SRT and WebVTT.
    #[arg(long, default_value = "base.en")]
    model: String,
    /// Force a spoken language, e.g. hi with --model base. Otherwise auto-detect.
    #[arg(long)]
    language: Option<String>,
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
                language: args.language,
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
    if let Err(err) = run(Args::parse()) {
        if err.is::<media_brain::SpeechUnavailable>() {
            eprintln!(
                "Local transcription stopped. Connect once to get the model or retry with --model sidecars."
            );
            std::process::exit(media_brain::SpeechUnavailable::EXIT_CODE);
        }
        eprintln!(
            "Indexing stopped. Check the source files, speech model, FFmpeg and available disk space. Retry to resume."
        );
        std::process::exit(1);
    }
}
