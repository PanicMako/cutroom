//! Exercise a trusted offline installer. The optional window audit also
//! launches the six desktops through the production shell.
//! Use the release xtask built with the same publisher key as the app.
use crate::ui;
use anyhow::{Result, ensure};
use craft_adapter::{APPS, App};
use module_manager::{Action, Manager, ModuleHome, Repository};
use std::{env, fs, path::Path, process::Command};

fn command(program: &Path, bin: &Path, profile: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_clear().current_dir(profile);
    for name in [
        "HOME",
        "USER",
        "TMPDIR",
        "TMP",
        "TEMP",
        "LANG",
        "LC_ALL",
        "USERPROFILE",
        "SYSTEMROOT",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "LOCALAPPDATA",
        "APPDATA",
        "XDG_RUNTIME_DIR",
    ] {
        if let Some(value) = env::var_os(name) {
            cmd.env(name, value);
        }
    }
    // Only the shipping media tools are on PATH. The packaged CLI must
    // locate its siblings, sample and built-in editors by itself.
    cmd.env("PATH", bin).env("CUTROOM_DATA_DIR", profile);
    cmd
}

fn agent_command(cli: &Path, bin: &Path, profile: &Path, id: &str) -> Command {
    let mut cmd = command(cli, bin, profile);
    // Exercise the same runtime search as a desktop launch.
    #[cfg(unix)]
    cmd.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
    #[cfg(windows)]
    cmd.env("PATH", env::var_os("PATH").unwrap_or_default());
    cmd.args(["check-agent", id]);
    cmd
}

/// Live opt-in check. Download into a new store and use the shipped client
/// without registering any previously installed adapter or sending a prompt.
pub fn registry_check(cli: &Path) -> Result<()> {
    use acp_client::{AgentAction, Registry, discover_at, manage_agent, managed_agents};
    let cli = cli.canonicalize()?;
    let bin = cli
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Choose the installed CLI."))?;
    ensure!(
        cli.is_file()
            && bin
                .join(format!("cutroom-mcp{}", env::consts::EXE_SUFFIX))
                .is_file(),
        "Choose the installed CLI next to its MCP helper."
    );
    let profile = tempfile::Builder::new().prefix("ACP registry ").tempdir()?;
    let folder = profile.path().join("agents");
    let catalog = Registry::load(&folder)?;
    for id in ["codex", "claude"] {
        let entry = catalog
            .entry(id)
            .ok_or_else(|| anyhow::anyhow!("Missing {id} in the ACP Registry."))?;
        let agent = entry.install(&folder)?;
        let discovered = || {
            discover_at(&[], &folder, &[])
                .into_iter()
                .find(|item| item.id == id)
                .and_then(|item| item.adapter)
        };
        ensure!(
            agent.id == id
                && agent.command.starts_with(&folder)
                && discovered().as_ref() == Some(&agent),
            "A fresh {id} install was not discovered."
        );
        manage_agent(&folder, id, AgentAction::Disable)?;
        let probe = || agent_command(&cli, bin, profile.path(), id).output();
        let blocked = probe()?;
        ensure!(
            discovered().is_none()
                && blocked.status.code() == Some(1)
                && String::from_utf8_lossy(&blocked.stderr).contains("Agent not found."),
            "The disabled {id} provider must stay unavailable even with another copy on PATH."
        );
        manage_agent(&folder, id, AgentAction::Enable)?;
        let checked = probe()?;
        let summary = String::from_utf8(checked.stdout)?;
        ensure!(
            discovered().as_ref() == Some(&agent)
                && checked.status.success()
                && summary.lines().next()
                    == Some(&format!("{id} · ACP v1 · adapter {}", entry.version))
                && summary.lines().last()
                    == Some("41 chat tools on 5 MCP services. No prompt sent."),
            "The packaged CLI did not confirm the registry version of {id} and its default tools."
        );
        println!("{}", summary.trim());
        manage_agent(&folder, id, AgentAction::Uninstall)?;
        ensure!(
            discovered().is_none()
                && !agent.command.exists()
                && managed_agents(&folder)?.is_empty(),
            "The {id} registry installation was not removed."
        );
        println!("{id} · fresh install, disable, re-enable and removal verified");
    }
    Ok(())
}

/// Use only the installed adapter executable paths. No personal settings,
/// credentials or custom launch arguments go into the disposable profile.
fn check_agents(cli: &Path, bin: &Path, profile: &Path, editors: usize) -> Result<()> {
    let adapters = acp_client::discover()?;
    let folder = profile.join("agents");
    fs::create_dir_all(&folder)?;
    for (id, name) in [("codex", "Codex"), ("claude", "Claude Code")] {
        let adapter = adapters
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| a.adapter.as_ref())
            .filter(|a| a.args.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Install the standard {id} ACP adapter first."))?;
        project::save_json(
            &folder.join(format!("{id}.json")),
            &acp_client::Agent::new(id, name, adapter.command.clone(), vec![]),
        )?;
        let result = agent_command(cli, bin, profile, id).output()?;
        let summary = String::from_utf8(result.stdout)?;
        ensure!(
            result.status.success()
                && summary.starts_with(&format!("{id} · ACP v1 · adapter "))
                && summary.contains(&format!("on {} MCP services. No prompt sent.", editors + 3)),
            "The installed {id} adapter or its {editors}-editor tool catalog failed."
        );
        println!("Packaged CLI · {editors} editors · {}", summary.trim());
    }
    Ok(())
}

pub fn check(content: &Path, agents: bool, window: bool) -> Result<()> {
    let content = content.canonicalize()?;
    let bin = content.join(if cfg!(target_os = "macos") {
        "MacOS"
    } else {
        "bin"
    });
    let resources = content.join("Resources");
    let modules = resources.join("modules");
    let index = if let Some(sidecar) = env::var_os("CUTROOM_TEST_EDITORS") {
        Path::new(&sidecar).canonicalize()?.join("index.json")
    } else {
        resources.join("catalog/index.json")
    };
    let repository = Repository::local(&index, Repository::trusted_key())?;
    let output = ui::fresh("installed-check")?;
    let profile = tempfile::Builder::new()
        .prefix("offline profile ")
        .tempdir_in(&output)?;
    let home = ModuleHome::with_bundle(profile.path(), &modules);
    let manager = Manager::new(home, Some(repository));
    let catalog = manager.available()?;
    ensure!(
        catalog.len() == APPS.len(),
        "Expected the complete offline catalog."
    );
    let cli = bin.join(format!("cutroom-cli{}", env::consts::EXE_SUFFIX));
    if agents {
        check_agents(&cli, &bin, profile.path(), 2)?;
    }
    for app in APPS {
        let bundled = matches!(app, App::Video | App::Motion);
        let before = manager.status(app)?;
        ensure!(
            before.enabled == bundled && before.version.is_some() == bundled,
            "Unexpected first-run state for {app:?}."
        );
        if !bundled {
            ensure!(
                manager.apply(app, Action::Install)?.enabled,
                "Could not install {app:?}."
            );
        }
        let disabled = manager.apply(app, Action::Disable)?;
        ensure!(
            !disabled.enabled
                && [false, true]
                    .iter()
                    .all(|&cli| manager.home.resolve(app, cli).is_none()),
            "{app:?} still available after disabling."
        );
        let active = manager.apply(app, Action::Enable)?;
        ensure!(
            active.enabled
                && active.bundled == bundled
                && active.version
                    == Some(module_manager::build_version(
                        app,
                        module_manager::pins().bundle_revision
                    )),
            "Failed to restore {app:?} at the pinned revision."
        );
        println!("{app:?} · verified both launch paths, disable and enable");
    }
    if agents {
        check_agents(&cli, &bin, profile.path(), APPS.len())?;
    }
    ensure!(
        !bin.join(format!("mock-agent{}", env::consts::EXE_SUFFIX))
            .exists(),
        "Test agent in the shipping package."
    );
    let adapter = profile
        .path()
        .join(format!("acceptance-peer{}", env::consts::EXE_SUFFIX));
    fs::copy(ui::executable("mock-agent"), &adapter)?;
    let registrations = profile.path().join("agents");
    fs::create_dir_all(&registrations)?;
    project::save_json(
        &registrations.join("custom.json"),
        &[acp_client::Agent::new(
            "acceptance-peer",
            "Test ACP peer",
            adapter.clone(),
            vec![],
        )],
    )?;
    ensure!(
        command(&cli, &bin, profile.path())
            .args([
                "run",
                "--demo",
                "--agent",
                "acceptance-peer",
                "--versions",
                "5",
                "--speech",
                "sidecars",
                "--full-pack",
                "--out"
            ])
            .arg(&output)
            .status()?
            .success(),
        "The offline package failed to export the sample."
    );
    let report: render_farm::Report =
        serde_json::from_slice(&fs::read(output.join("report.json"))?)?;
    ensure!(
        report.agent == "acceptance-peer"
            && report.pack.full
            && report.pack.alternate_aspects.len() == 10,
        "The installed CLI did not produce a full export."
    );
    let project = crate::verify::safe(&output, &report.project)?;
    let history = project::Project::open(&project)?.history()?;
    ensure!(
        ["write_plan", "preview", "export"].iter().all(|&op| history
            .iter()
            .any(|h| h["actor"] == "agent" && h["action"] == op)),
        "Incomplete ACP run in the installed package."
    );
    let movie = crate::verify::safe(&project, Path::new("renders/final/v1.mp4"))?;
    let original = media_brain::hash(&movie)?;
    // A managed tool must reinstall from the signed catalog, while a
    // built-in one reactivates straight from the read-only installation.
    for app in [App::Photo, App::Video] {
        let prior = manager.status(app)?;
        let removed = manager.apply(app, Action::Uninstall)?;
        ensure!(
            !removed.enabled && removed.version.is_none() && removed.last_used == prior.version,
            "The package did not fully remove {app:?}."
        );
        let restored = manager.apply(app, Action::Reinstall)?;
        ensure!(
            restored.enabled
                && restored.bundled == prior.bundled
                && restored.version == prior.version,
            "The offline package did not restore {app:?}."
        );
        ensure!(
            original == media_brain::hash(&movie)?,
            "A tool change altered the master."
        );
        println!("{app:?} · removed and reinstalled, saved movie unchanged");
    }
    // The verifier is a separate process so its adapter reads the same
    // temporary profile and cannot fall back to the checkout's editor CLIs.
    ensure!(
        command(&env::current_exe()?, &bin, profile.path())
            .env("CUTROOM_MODULE_DIR", &modules)
            .arg("verify-outputs")
            .arg(&output)
            .status()?
            .success(),
        "The reinstalled editors could not verify the shipped output."
    );
    if window {
        fs::remove_file(registrations.join("custom.json"))?;
        fs::remove_file(adapter)?;
        let program = bin.join(format!(
            "{}{}",
            project::BRAND.name,
            env::consts::EXE_SUFFIX
        ));
        let mut shell = command(&program, &bin, profile.path());
        shell.env("CUTROOM_CHECK_FINISHED_EDIT", "1");
        for key in [
            "DISPLAY",
            "XAUTHORITY",
            "WAYLAND_DISPLAY",
            "DBUS_SESSION_BUS_ADDRESS",
        ] {
            if let Some(value) = env::var_os(key) {
                shell.env(key, value);
            }
        }
        let dir = output.join("window");
        fs::create_dir(&dir)?;
        crate::single_window::audit(shell, &dir, &project)?;
        let report: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
        for name in ["versions", "appearance", "review", "quick-video"] {
            let shot = &report["shots"][name];
            ensure!(
                shot["native"] == true
                    && shot["plans"] == 5
                    && shot["agent_confirmed"] == false
                    && shot["agent_selection"] != "mock"
                    && shot["agent_selection"] != "acceptance-peer"
                    && !shot.to_string().contains("Scripted agent")
                    && dir.join(format!("{name}.png")).is_file(),
                "The installed {name} view did not preserve the project and agent choice."
            );
            if name != "appearance" {
                let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
                ensure!(
                    ui::has_label(
                        shot,
                        &image,
                        "Restored 5 versions. Open Export to see your movies."
                    ) && !shot.to_string().contains("Some lines need a shot"),
                    "The finished project in {name} still shows import guidance."
                );
                if agents {
                    ensure!(
                        shot["agent_selection"] == "codex" && ui::has_label(shot, &image, "Codex"),
                        "The installed {name} view lost the first detected provider."
                    );
                }
            }
        }
        ensure!(
            report["shots"]["versions"]["step"] == 2
                && report["shots"]["review"]["step"] == 3
                && report["shots"]["version-five"]["selection"] == 4
                && report["shots"]["review"]["selection"] == 0
                && report["shots"]["quick-video"]["tab"] == 1
                && report["shots"]["quick-video"]["full"] == false,
            "The installed app did not show the requested views."
        );
        let menu = image::open(dir.join("version-menu.png"))?.to_rgb8();
        for text in [
            "Choose a version",
            "V1    Lead with the payoff    ·    0:15",
            "V5    Follow the reference rhythm    ·    0:15",
        ] {
            ensure!(
                ui::has_label(&report["shots"]["version-menu"], &menu, text),
                "The compact version picker obscured {text}."
            );
        }
        ensure!(
            original == media_brain::hash(&movie)?,
            "Opening editors changed the exported master."
        );
    }
    println!("Offline package verified in {}", output.display());
    Ok(())
}
