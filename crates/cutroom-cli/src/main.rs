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
fn run(args: Args) -> anyhow::Result<()> {
    let Action::Run {
        input,
        out,
        versions,
        agent,
    } = args.command;
    anyhow::ensure!(
        matches!(agent.as_str(), "mock" | "rules"),
        "Choose the local rule planner to build this project."
    );
    let queue =
        render_farm::Queue::new(|e| eprintln!("{}  {}  {:.0}%", e.id, e.stage, e.fraction * 100.));
    let (project, library) = render_farm::import(&input, &out, &agent, &queue)?;
    let brief = planner::Brief {
        versions: versions as usize,
        ..Default::default()
    };
    project::save_json(&project.root.join("brief.json"), &brief)?;
    let plans = planner::plan_versions(&library, &brief)?;
    for plan in &plans {
        planner::agent::write_plan(&project, &library, plan)?;
    }
    let previews = render_farm::previews(&project, &library, &plans, &queue)?;
    let report = render_farm::export(&project, &library, &plans, previews, &queue)?;
    project::save_json(&out.join("report.json"), &report)?;
    println!(
        "Saved {} versions in {}",
        plans.len(),
        project.root.display()
    );
    Ok(())
}
fn main() {
    if let Err(e) = run(Args::parse()) {
        eprintln!(
            "{} could not finish the export. Check the source files, available space and installed modules.",
            project::BRAND.name
        );
        if cfg!(debug_assertions) && std::env::var_os("CUTROOM_DIAGNOSTICS").is_some() {
            eprintln!("{e:#}");
        }
        std::process::exit(1);
    }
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
