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
        #[arg(long, default_value = "rules")]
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
    let selected = match agent.as_str() {
        "rules" => None,
        "mock" => Some(acp_client::Agent::new(
            "mock",
            "Scripted agent",
            mcp_hub::sibling("mock-agent")?,
            vec![],
        )),
        name => Some(acp_client::resolve(name)?),
    };
    let label = selected.as_ref().map_or("rules", |a| a.id.as_str());
    let queue =
        render_farm::Queue::new(|e| eprintln!("{}  {}  {:.0}%", e.id, e.stage, e.fraction * 100.));
    let (project, library) = render_farm::import(&input, &out, label, &queue)?;
    let brief = planner::Brief {
        versions: versions as usize,
        ..Default::default()
    };
    project::save_json(&project.root.join("brief.json"), &brief)?;
    let report = if let Some(agent) = selected {
        let binary = mcp_hub::sibling("cutroom-mcp")?;
        let request = mcp_hub::SessionRequest {
            project: &project,
            agent: &agent,
            binary: &binary,
            action: mcp_hub::Action::All,
        };
        let result = mcp_hub::run_task(&acp_client::Manager::default(), request, |event| {
            match event {
                acp_client::Event::Connected(_) => {
                    eprintln!("Connected to {} over ACP", agent.name)
                }
                acp_client::Event::Permission { kind, .. } => {
                    eprintln!("Declined an unapproved {kind} request.")
                }
                acp_client::Event::Tool { title, status } => {
                    let safe = title
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || " ._-()".contains(c))
                        && title.len() < 100;
                    if safe
                        && (title.starts_with("mcp__")
                            || title.starts_with("cutroom-")
                            || agent.id == "mock")
                    {
                        eprintln!("{title}  {status}");
                    } else {
                        eprintln!("Agent tool  {status}");
                    }
                }
                _ => {}
            }
            false
        })?;
        eprintln!("Finished {} ACP tool calls", result.calls);
        serde_json::from_slice(&std::fs::read(project.root.join("report.json"))?)?
    } else {
        let plans = planner::plan_versions(&library, &brief)?;
        for plan in &plans {
            planner::agent::write_plan(&project, &library, plan)?;
        }
        let previews = render_farm::previews(&project, &library, &plans, &queue)?;
        render_farm::export(&project, &library, &plans, previews, &queue)?
    };
    project::save_json(&out.join("report.json"), &report)?;
    println!(
        "Saved {} versions in {}",
        report.versions,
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
