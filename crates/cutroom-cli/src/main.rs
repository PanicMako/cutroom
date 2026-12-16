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
    /// Check an installed ACP adapter and its chat tools without sending a model prompt.
    CheckAgent {
        /// An explicit adapter ID, such as codex or claude.
        agent: String,
    },
    Run(RunArgs),
}
#[derive(clap::Args)]
struct RunArgs {
    #[arg(long = "in", required_unless_present = "demo")]
    input: Option<PathBuf>,
    /// Use the sample project included with this installation.
    #[arg(long, conflicts_with = "input")]
    demo: bool,
    #[arg(long)]
    out: PathBuf,
    /// Override the brief's version count. Defaults to five for a new brief.
    #[arg(long,value_parser=clap::value_parser!(u8).range(1..=10))]
    versions: Option<u8>,
    /// Choose an ACP agent, auto for discovery, or rules for offline auto-edit without AI.
    #[arg(long, default_value = "auto")]
    agent: String,
    /// Local speech mode. Sidecars reads matching SRT or WebVTT files without a download.
    #[arg(long, value_enum, default_value = "english")]
    speech: media_brain::Speech,
    /// Include widescreen, square and portrait masters with publishing copy.
    #[arg(long)]
    full_pack: bool,
    /// Optional saved creative settings for this shoot.
    #[arg(long)]
    brief: Option<PathBuf>,
}
fn check_agent(requested: &str) -> Result<(), &'static str> {
    let id = acp_client::canonical_id(requested);
    let detected = acp_client::discover()
        .map_err(|_| "Could not read installed agents. Check the local application data folder.")?
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or("Agent not found. Open Choose an agent and install the adapter first.")?;
    let adapter = detected.adapter.as_ref().ok_or(
        "Only the provider CLI was found. Select Get adapter in Choose an agent and retry.",
    )?;
    let connection = acp_client::Manager::default()
        .check_connection(&detected)
        .map_err(
            |_| "The adapter did not connect. Check its installation and runtime, then retry.",
        )?;
    let version = connection
        .version
        .map_or_else(|| "version unavailable".to_owned(), |v| v.to_string());
    println!("{id} · ACP v{} · adapter {version}", connection.protocol);
    match connection.signed_in {
        Some(true) => println!("CLI signed in."),
        Some(false) => {
            if let Some(command) = connection.companion_login {
                let terminal = if cfg!(windows) {
                    "PowerShell"
                } else {
                    "a terminal"
                };
                println!("Sign in for editing. Run this command in {terminal}.\n{command}");
            } else if let Some(login) = acp_client::login_command(id) {
                println!("Sign in required for editing. Run {login} in a terminal.");
            } else {
                println!("Sign in through the provider CLI before editing.");
            }
        }
        None => {
            if detected.cli.is_none()
                && let Some(login) = acp_client::login_command(id)
            {
                println!("Install the provider CLI if needed, then run {login} in a terminal.");
            } else {
                println!("Check sign-in with the provider CLI before editing.");
            }
        }
    }
    let binary = mcp_hub::sibling("cutroom-mcp")
        .map_err(|_| "The MCP helper is missing. Repair the installation and retry.")?;
    let entries = mcp_hub::check_chat_tools(adapter, &binary).map_err(|_| {
        if connection.signed_in == Some(false) {
            "The adapter connected but could not list its tools. Sign in, then check again."
        } else {
            "The agent could not list every service. Check sign-in and update the adapter."
        }
    })?;
    let tools = entries.values().map(Vec::len).sum::<usize>();
    println!(
        "{tools} chat tools on {} MCP services. No prompt sent.",
        entries.len()
    );
    Ok(())
}

fn read_brief(
    path: Option<PathBuf>,
    versions: Option<u8>,
    full_pack: bool,
) -> anyhow::Result<planner::Brief> {
    let mut brief: planner::Brief = if let Some(path) = path {
        serde_json::from_slice(&std::fs::read(path)?)?
    } else {
        Default::default()
    };
    if let Some(count) = versions {
        brief.versions = count as usize;
    }
    anyhow::ensure!(
        (1..=10).contains(&brief.versions),
        "Choose one to ten versions."
    );
    brief.full_pack |= full_pack;
    brief.look().validate()?;
    Ok(brief)
}
fn run(args: RunArgs) -> anyhow::Result<()> {
    let RunArgs {
        input,
        demo: _,
        out,
        versions,
        agent,
        speech,
        full_pack,
        brief,
    } = args;
    let input = input.unwrap_or_else(project::demo);
    let brief = read_brief(brief, versions, full_pack)?;
    let selected = match agent.as_str() {
        "rules" => None,
        #[cfg(feature = "test-agent")]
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
    let (project, library) = render_farm::import_with_speech(&input, &out, label, &queue, speech)?;
    brief.save(&project)?;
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
                            || cfg!(feature = "test-agent") && agent.id == "mock")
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
            planner::review::save_plan(
                &project,
                &library,
                plan,
                "rules",
                "Planned the storyboard",
            )?;
        }
        let previews = render_farm::previews(&project, &library, &plans, &queue)?;
        render_farm::export(&project, &library, &plans, previews, &queue)?
    };
    project::save_json(&out.join("report.json"), &report)?;
    let count = report.versions;
    let noun = if count == 1 { "version" } else { "versions" };
    println!("Saved {count} {noun} in {}", project.root.display());
    Ok(())
}
fn main() {
    let result = match Args::parse().command {
        Action::Run(args) => run(args),
        Action::CheckAgent { agent } => {
            if let Err(problem) = check_agent(&agent) {
                eprintln!("{problem}");
                std::process::exit(1);
            }
            return;
        }
    };
    if let Err(e) = result {
        if let Some(problem) = e.downcast_ref::<acp_client::AgentProblem>() {
            eprintln!("{problem}");
            std::process::exit(1);
        }
        if e.is::<media_brain::SpeechUnavailable>() {
            eprintln!(
                "Local transcription stopped. Connect once for the speech model or use --speech sidecars to work offline."
            );
            std::process::exit(media_brain::SpeechUnavailable::EXIT_CODE);
        }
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
fn checking_an_adapter_requires_one_explicit_provider_and_no_project() {
    for id in ["codex", "claude", "claude-agent-acp"] {
        let args = Args::try_parse_from(["cli", "check-agent", id]).unwrap();
        assert!(matches!(args.command, Action::CheckAgent { agent } if agent == id));
    }
    assert!(Args::try_parse_from(["cli", "check-agent"]).is_err());
    assert!(Args::try_parse_from(["cli", "check-agent", "claude", "--demo"]).is_err());
}

#[test]
fn cli_loads_the_portable_brief_and_applies_only_explicit_overrides() -> anyhow::Result<()> {
    let sample =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/launch-brief.json");
    let original = read_brief(Some(sample.clone()), None, false)?;
    assert_eq!(original.versions, 5);
    assert!(original.full_pack);
    let one = read_brief(Some(sample), Some(1), false)?;
    assert_eq!(one.versions, 1);
    assert_eq!(one.look(), original.look());
    assert_eq!(read_brief(None, None, false)?, planner::Brief::default());
    assert!(read_brief(None, None, true)?.full_pack);
    Ok(())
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

#[test]
fn cli_requires_one_source_and_never_guesses_the_sample() {
    for (fields, valid) in [
        (vec![], false),
        (vec!["--in", "clips", "--demo"], false),
        (vec!["--demo"], true),
        (vec!["--in", "clips"], true),
    ] {
        let args = ["cli", "run", "--out", "pack"].into_iter().chain(fields);
        assert_eq!(Args::try_parse_from(args).is_ok(), valid);
    }
}
