use clap::Parser;
use std::path::PathBuf;
#[derive(Parser)]
struct Args {
    #[arg(long)]
    project: PathBuf,
    #[arg(long)]
    server: String,
}
fn main() {
    let args = Args::parse();
    if mcp_hub::Hub::new(&args.project, &args.server)
        .and_then(|mut hub| hub.serve(std::io::stdin().lock(), std::io::stdout().lock()))
        .is_err()
    {
        eprintln!("The tool connection closed. Reopen this project and retry.");
        std::process::exit(1);
    }
}
