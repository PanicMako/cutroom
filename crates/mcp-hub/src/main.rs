use anyhow::{Context, Result};
use clap::Parser;
use std::path::PathBuf;
#[derive(Parser)]
struct Args {
    #[arg(long, required_unless_present = "relay", conflicts_with = "relay")]
    project: Option<PathBuf>,
    #[arg(long, required_unless_present = "relay", conflicts_with = "relay")]
    server: Option<String>,
    #[arg(long)]
    relay: Option<String>,
}
fn run(args: Args) -> Result<()> {
    let input = std::io::stdin().lock();
    let output = std::io::stdout().lock();
    if let Some(address) = args.relay {
        mcp_hub::forward(&address, input, output)
    } else {
        mcp_hub::Hub::new(
            &args.project.context("Choose a project.")?,
            &args.server.context("Choose a tool server.")?,
        )?
        .serve(input, output)
    }
}
fn main() {
    if run(Args::parse()).is_err() {
        eprintln!("The tool connection closed. Reopen this project and retry.");
        std::process::exit(1);
    }
}
