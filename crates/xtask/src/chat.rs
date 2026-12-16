//! Exercise the real chat transport with an isolated synthetic project. No
//! provider messages, user project paths or tool arguments are printed.
use crate::{root, ui};
use acp_client::{Agent, Event, Manager};
use anyhow::{Result, ensure};
use mcp_hub::Chat;
use planner::{Brief, Graphic, GraphicKind, agent::read_plan, review};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

/// The regular test suite uses mock-agent. This opt-in protocol check uses
/// real adapter executables, with a disposable home and no provider account.
pub fn transport(registry: bool, native: bool) -> Result<()> {
    use anyhow::Context;
    use std::{env, process::Command};
    if native {
        ui::build_shell()?;
    }
    let scratch = tempfile::tempdir()?;
    let registry = registry
        .then(|| acp_client::Registry::load(scratch.path()))
        .transpose()?;
    let detected = if registry.is_none() {
        acp_client::discover()?
    } else {
        Vec::new()
    };
    for id in ["codex", "claude"] {
        let adapter = if let Some(catalog) = &registry {
            let entry = catalog.entry(id).context("Missing registry adapter.")?;
            println!("Testing {id} registry release {}", entry.version);
            entry.install(scratch.path())?
        } else {
            detected
                .iter()
                .find(|d| d.id == id)
                .and_then(|d| d.adapter.clone())
                .with_context(|| format!("Install {id} or use --registry."))?
        };
        ensure!(
            adapter.id == id && adapter.args.is_empty() && adapter.command.is_absolute(),
            "Use the standard {id} adapter or run with --registry."
        );
        let python = env::var_os("CUTROOM_PYTHON").unwrap_or_else(|| "python3".into());
        ensure!(
            Command::new(python)
                .arg(root().join("scripts/check_acp_transport.py"))
                .arg(env::current_exe()?)
                .arg(id)
                .arg(adapter.command)
                .args(native.then_some("--native"))
                .status()?
                .success(),
            "The {id} adapter failed the local tool exercise."
        );
    }
    Ok(())
}

pub fn connections(native: bool, tools: bool, registry: bool) -> Result<()> {
    let adapters = acp_client::discover()?;
    let mut checks = vec![];
    let mut missing = vec![];
    for id in ["codex", "claude"] {
        let Some(adapter) = adapters
            .iter()
            .find(|adapter| adapter.id == id && adapter.adapter.is_some())
        else {
            missing.push(id);
            continue;
        };
        let info = Manager::default().check_connection(adapter)?;
        ensure!(
            info.protocol == acp_client::ACP_VERSION,
            "{id} uses an incompatible protocol."
        );
        let state = match info.signed_in {
            Some(true) => "CLI signed in",
            Some(false) => "CLI sign-in required",
            None => "CLI status unavailable",
        };
        if tools {
            let entries = mcp_hub::check_chat_tools(
                adapter.adapter.as_ref().unwrap(),
                &ui::executable("cutroom-mcp"),
            )?;
            let names = entries
                .values()
                .flatten()
                .map(String::as_str)
                .collect::<Vec<_>>();
            ensure!(
                entries.len() == 9,
                "Install all six editors to test the full tool catalog."
            );
            for name in [
                "summary",
                "get_brief",
                "validate_plan",
                "write_plan",
                "video.trim",
                "video.move",
                "video.transition",
                "video.color",
                "video.level",
                "motion.title",
                "sound.level",
                "photo.cover",
            ] {
                ensure!(names.contains(&name), "{id} did not discover {name}.");
            }
            ensure!(
                !names.contains(&"export") && !names.contains(&"preview"),
                "The chat probe exposed rendering."
            );
            println!(
                "{id} · {} chat tools on {} MCP services · no prompt or tool call",
                names.len(),
                entries.len()
            );
        }
        checks.push((adapter, info.clone()));
        let version = info
            .version
            .map(|v| v.to_string())
            .unwrap_or_else(|| "version unavailable".into());
        println!(
            "{id} · ACP v{} · adapter {version} · {state} · no prompt sent",
            info.protocol
        );
    }
    ensure!(
        missing.is_empty(),
        "Install the missing adapters in Choose an agent: {}",
        missing.join(", ")
    );
    if native {
        use std::{env, fs, process::Command};
        ui::build_shell()?;
        let dir = ui::fresh("acp-check")?;
        let modules = tempfile::tempdir_in(&dir)?;
        ui::default_bundle(modules.path(), true)?;
        let catalog = registry
            .then(|| acp_client::Registry::load(&dir.join("profile/agents")))
            .transpose()?;
        // Resolve the actual installed adapter filenames through PATH. No
        // credentials or user registrations enter the disposable profile.
        let mut path = vec![];
        for (provider, _) in &checks {
            let command = &provider.adapter.as_ref().unwrap().command;
            path.push(command.parent().unwrap().to_owned());
        }
        path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        println!("Native adapter checks in {}", dir.display());
        ui::run(
            Command::new(ui::executable("shell"))
                .env("CUTROOM_CHECK_ACP", if registry { "registry" } else { "1" })
                .env("CUTROOM_NATIVE_TEST", "1")
                .env("CUTROOM_DATA_DIR", dir.join("profile"))
                .env("CUTROOM_MODULE_DIR", modules.path())
                .env_remove("CUTROOM_CLI_DIR")
                .env("PATH", env::join_paths(path)?)
                .args(ui::review_args())
                .arg("--on-demand")
                .arg("--default-check")
                .arg(&dir)
                .arg("--output")
                .arg(dir.join("projects")),
            100,
        )?;
        let data: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
        ensure!(
            data["error"].is_null(),
            "Adapter check failed: {}",
            data["error"]
        );
        for (n, name) in ["codex-connection", "claude-connection"].iter().enumerate() {
            let shot = &data["shots"][name];
            let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
            ensure!(
                shot["light"] == ui::light_review(),
                "Wrong theme for {name}."
            );
            ensure!(
                shot["native"] == true
                    && shot["agent_confirmed"] == false
                    && shot["agent_selection"] == "codex",
                "{name} lost the native window or changed the provider or consent."
            );
            for text in ["Codex", "Claude Code", "Check connection"] {
                ensure!(ui::has_label(shot, &image, text), "{name} obscured {text}.");
            }
            let results: Vec<_> = shot["labels"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|label| label["text"].as_str())
                .filter(|s| s.starts_with("ACP v1"))
                .collect();
            ensure!(
                results.len() == n + 1,
                "Missing or duplicate connection result in {name}."
            );
            for ((provider, info), row) in checks.iter().zip(results) {
                let status = match info.signed_in {
                    Some(true) => "CLI signed in",
                    Some(false) => "Sign in required",
                    None => "Adapter connected",
                };
                ensure!(
                    info.version
                        .as_ref()
                        .is_none_or(|version| row.contains(&format!("Adapter {version}")))
                        && row.ends_with(status)
                        && ui::has_label(shot, &image, row),
                    "{name} didn't display the verified {} version or sign-in result.",
                    provider.id
                );
                if info.signed_in == Some(false) {
                    let cmd = acp_client::login_command(&provider.id).unwrap();
                    ensure!(
                        ui::has_label(shot, &image, &format!("Run {cmd} in a terminal."))
                            && ui::has_label(shot, &image, "Copy command"),
                        "Missing local sign-in guidance."
                    );
                }
            }
        }
        println!(
            "Native picker · Codex and Claude connections visible · provider choice and consent unchanged"
        );
        if let Some(catalog) = catalog {
            use anyhow::Context;
            let codex = catalog
                .entry("codex")
                .context("Codex missing from the registry")?;
            let claude = catalog
                .entry("claude")
                .context("Claude missing from the registry")?;
            let packages = [codex, claude].map(|e| format!("{}  ·  {}", e.name, e.version));
            for name in [
                "agent-registry",
                "registry-search",
                "registry-empty",
                "registry-hidden",
                "registry-compact",
            ] {
                let shot = &data["shots"][name];
                let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
                ensure!(
                    shot["native"] == true
                        && shot["light"] == ui::light_review()
                        && shot["agent_selection"] == "codex"
                        && shot["agent_confirmed"] == false,
                    "Registry interaction changed the agent or consent."
                );
                let visible = |text| ui::has_label(shot, &image, text);
                match name {
                    "agent-registry" | "registry-compact" => ensure!(
                        packages.iter().all(|s| visible(s))
                            && visible("ACP Registry")
                            && visible("Search the ACP Registry")
                            && visible("Hide registry")
                            && visible("Install")
                            && visible(codex.runtime_hint())
                            && visible(claude.runtime_hint()),
                        "The registry lost a provider, version or runtime requirement."
                    ),
                    "registry-search" => ensure!(
                        visible(&packages[1]) && !visible(&packages[0]) && visible("Install"),
                        "Registry search did not isolate Claude."
                    ),
                    "registry-hidden" => ensure!(
                        visible("Add agent") && !visible("Install") && !visible("ACP Registry"),
                        "Closing the registry left its controls in the picker."
                    ),
                    _ => ensure!(
                        visible("No matching agents. Try another name.") && !visible("Install"),
                        "Empty registry search offered an unrelated installation."
                    ),
                }
            }
            println!(
                "Native registry · both packages and runtimes visible · search, empty results, hide and compact reopen passed"
            );
        }
    }
    Ok(())
}
pub fn check(real: bool, requested: Option<&str>) -> Result<()> {
    let agent = if real {
        let id = requested.unwrap_or("auto");
        let chosen = acp_client::resolve(id)?;
        ensure!(
            id == "auto" || chosen.id == acp_client::canonical_id(id),
            "Wrong ACP adapter."
        );
        chosen
    } else {
        Agent::new(
            "mock",
            "Scripted agent",
            ui::executable("mock-agent"),
            vec![],
        )
    };
    let out = ui::fresh("chat-check")?;
    let (project, library) = render_farm::import(
        &root().join("fixtures/launch-demo"),
        &out,
        &agent.id,
        &render_farm::Queue::default(),
    )?;
    let brief = Brief {
        versions: 1,
        ..Default::default()
    };
    brief.save(&project)?;
    let before = planner::plan_versions(&library, &brief)?.remove(0);
    review::save_plan(&project, &library, &before, "user", "Sample starting point")?;
    let mut expected = before.clone();
    let beat = expected.beat_at(4.).unwrap();
    let start = expected.timeline().nth(beat).unwrap().0;
    expected.beats[beat].motion_graphics.push(Graphic {
        kind: GraphicKind::LowerThird,
        text: "Deep focus".into(),
        at_s: 4. - start,
        duration_s: 0.5,
    });
    expected.validate(&library)?;
    if std::env::var_os("CUTROOM_NATIVE_TRANSPORT").is_some() {
        ensure!(
            real && matches!(
                agent.id.as_str(),
                "codex-local-fixture" | "claude-local-fixture"
            ),
            "Native transport checks only accept an isolated test adapter."
        );
        planner::Inputs::capture(&project, &library)?.save(&project)?;
        native_edit(&out, &project, &agent)?;
        return verify_revision(&project, &expected);
    }
    let questions = Arc::new(AtomicUsize::new(0));
    let count = questions.clone();
    let calls = Arc::new(Mutex::new(vec![]));
    let tools = calls.clone();
    let mut chunks = 0;
    let completed = mcp_hub::run_chat(
        &Manager::default(),
        Chat {
            project: &project,
            draft_brief: None,
            agent: &agent,
            binary: &ui::executable("cutroom-mcp"),
            message: "At the playhead in the selected storyboard add exactly one lower third with text Deep focus for 0.5 seconds. Keep all other decisions identical. Use a revision. Check your work and tell me when it is saved.",
            previous: &[],
            workspace: "Studio",
            selected: Some("v1"),
            playhead_s: 4.,
            unavailable: &[],
            editors: &[],
            activity: Some(Arc::new(move |name, status| {
                if status == Some(true) {
                    tools.lock().unwrap().push(name);
                }
            })),
        },
        Arc::new(move |prompt| {
            // This callback is available only for the isolated test project.
            count.fetch_add(1, Ordering::SeqCst) == 0
                && prompt.contains("Update V1")
                && prompt.contains("Deep focus")
        }),
        |event| {
            if matches!(event, Event::Message(ref s) if !s.trim().is_empty()) {
                chunks += 1;
            }
            false
        },
    )?;
    let calls = calls.lock().unwrap();
    for required in [
        "summary",
        "get_brief",
        "get_plan",
        "validate_plan",
        "write_plan",
    ] {
        ensure!(
            calls.iter().any(|op| op == required),
            "Missing successful chat tool {required}."
        );
    }
    ensure!(
        chunks > 0 && completed.calls >= 5 && questions.load(Ordering::SeqCst) == 1,
        "Missing response or unexpected approvals."
    );
    verify_revision(&project, &expected)?;
    println!(
        "{} · {} ACP calls · {} message chunks · one approval · exact 4.00–4.50 s lower third · all other decisions identical · {}",
        agent.name,
        completed.calls,
        chunks,
        out.display()
    );
    Ok(())
}

fn verify_revision(project: &project::Project, expected: &planner::EditPlan) -> Result<()> {
    ensure!(
        read_plan(&project.root, "v1")? == *expected,
        "Unrelated edits or missing graphic."
    );
    let history = project.history()?;
    let row = history.last().unwrap();
    ensure!(
        row["actor"] == "agent"
            && row["action"] == "write_plan"
            && row["detail"]["planning"]["validated"] == true
            && row["detail"]["planning"]["source"] == "direct"
            && row["detail"]["planning"]["notation"] == "revision"
            && history
                .iter()
                .filter(|r| r["actor"] == "agent" && r["action"] == "write_plan")
                .count()
                == 1,
        "Expected exactly one validated direct revision in chat history."
    );
    Ok(())
}

fn native_edit(out: &std::path::Path, project: &project::Project, agent: &Agent) -> Result<()> {
    use anyhow::Context;
    use std::{fs, process::Command};
    let dir = out.canonicalize()?;
    let modules = tempfile::tempdir_in(&dir)?;
    ui::default_bundle(modules.path(), true)?;
    let profile = tempfile::tempdir_in(&dir)?;
    let agents = profile.path().join("agents");
    fs::create_dir(&agents)?;
    project::save_json(&agents.join("custom.json"), &[agent])?;
    println!("Native {} chat in {}", agent.id, dir.display());
    ui::run(
        Command::new(ui::executable("shell"))
            .env("CUTROOM_NATIVE_TEST", "1")
            .env("CUTROOM_DATA_DIR", profile.path())
            .env("CUTROOM_MODULE_DIR", modules.path())
            .args(ui::review_args())
            .arg("--on-demand")
            .arg("--default-check")
            .arg(&dir)
            .arg(&project.root),
        90,
    )?;
    let data: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
    ensure!(
        data["error"].is_null(),
        "Chat check failed: {}",
        data["error"]
    );
    let shots = &data["shots"];
    for (name, words) in [
        ("chat-provider", &[agent.name.as_str(), "Select"][..]),
        ("chat-draft", &["Add Deep focus at 0:04 for 0.5 s", "Send"]),
        (
            "chat-approval",
            &["Review change", "Allow once", "Decline", "Stop"],
        ),
        (
            "chat-edited",
            &[
                "Save the storyboard",
                "Read the storyboard",
                "Saved the lower third.",
                "Clear chat",
            ],
        ),
    ] {
        let shot = &shots[name];
        ensure!(
            shot["native"] == true
                && shot["light"] == ui::light_review()
                && shot["agent_selection"] == agent.id
                && shot["agent_confirmed"] == (name != "chat-provider"),
            "Unexpected window, provider or consent at {name}."
        );
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        for word in words {
            ensure!(
                ui::has_label(shot, &image, word),
                "Missing {word} at {name}."
            );
        }
        ensure!(
            shot["labels"]
                .as_array()
                .context("Missing chat labels.")?
                .iter()
                .all(|item| {
                    let line = item["text"].as_str().unwrap_or("");
                    !line.contains("127.0.0.1:")
                        && !line.contains("Defaulting to fallback metadata")
                }),
            "A provider diagnostic was displayed as the answer."
        );
    }
    let approval = shots["chat-approval"]["chat_approval"]
        .as_str()
        .context("Missing approval.")?;
    ensure!(
        approval.contains("Update V1")
            && approval.contains("Deep focus")
            && approval.contains("4.00–4.50 s")
            && shots["chat-edited"]["chat_approval"].is_null()
            && shots["chat-edited"]["chat_active"] == true
            && shots["chat-edited"]["task"].is_null(),
        "The proposed edit or completion state was incorrect."
    );
    let expected = serde_json::json!([
        ["summary", true],
        ["get_brief", true],
        ["get_plan", true],
        ["validate_plan", true],
        ["write_plan", true],
        ["get_plan", true]
    ]);
    ensure!(
        shots["chat-approval"]["chat_tools"][4] == serde_json::json!(["write_plan", null])
            && shots["chat-edited"]["chat_tools"] == expected,
        "Expected one pending save, then six successful tools."
    );
    Ok(())
}
