use clap::{Parser, Subcommand};
use std::path::PathBuf;
#[derive(Parser)]
#[command(version)]
struct Args {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    Run {
        #[arg(long = "in")]
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long,default_value_t=5,value_parser=clap::value_parser!(u8).range(1..=10))]
        versions: u8,
        #[arg(long, default_value = "auto")]
        agent: String,
    },
}
fn main() {
    let _args = Args::parse();
    eprintln!(
        "{} needs the render tools. Check the project setup.",
        project::BRAND.name
    );
    std::process::exit(1);
}
#[test]
fn cli_enforces_version_limits() {
    for n in [0, 1, 5, 10, 11] {
        let args = Args::try_parse_from([
            "cli",
            "run",
            "--in",
            "clips",
            "--out",
            "pack",
            "--versions",
            &n.to_string(),
        ]);
        assert_eq!(args.is_ok(), (1..=10).contains(&n));
    }
}
