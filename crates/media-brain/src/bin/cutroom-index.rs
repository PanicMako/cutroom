//! Standard MCP stdio entry point for a previously indexed project.
use clap::Parser;
use media_brain::{Index, service};
#[derive(Parser)]
struct Args {
    #[arg(long)]
    project: std::path::PathBuf,
}
fn main() {
    let args = Args::parse();
    if Index::open(&args.project)
        .and_then(|db| service::serve(&db, std::io::stdin().lock(), std::io::stdout().lock()))
        .is_err()
    {
        eprintln!("The index connection closed. Reopen the project and retry.");
        std::process::exit(1);
    }
}
