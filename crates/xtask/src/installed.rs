//! Exercise a trusted offline installer without launching any desktop editors.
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

pub fn check(content: &Path) -> Result<()> {
    let content = content.canonicalize()?;
    let bin = content.join(if cfg!(target_os = "macos") {
        "MacOS"
    } else {
        "bin"
    });
    let resources = content.join("Resources");
    let modules = resources.join("modules");
    let index = resources.join("catalog/index.json");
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
    let cli = bin.join(format!("cutroom-cli{}", env::consts::EXE_SUFFIX));
    ensure!(
        !bin.join(format!("mock-agent{}", env::consts::EXE_SUFFIX))
            .exists(),
        "Test agent in the shipping package."
    );
    let adapter = profile
        .path()
        .join(format!("acceptance-peer{}", env::consts::EXE_SUFFIX));
    fs::copy(ui::executable("mock-agent"), &adapter)?;
    let agents = profile.path().join("agents");
    fs::create_dir_all(&agents)?;
    project::save_json(
        &agents.join("custom.json"),
        &[acp_client::Agent::new(
            "acceptance-peer",
            "Test ACP peer",
            adapter,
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
    println!("Offline package verified in {}", output.display());
    Ok(())
}
