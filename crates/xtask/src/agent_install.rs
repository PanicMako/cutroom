//! Optional live registry exercise. No model, user profile, or global agent is
//! needed. Only the app installs packages. Exercise the managed login path.
use crate::ui;
use acp_client::{AgentAction, Registry, discover_at, manage_agent, managed_agents};
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn runtime_paths(home: &Path) -> Result<Vec<PathBuf>> {
    let path = env::var_os("PATH").context("Install Node.js with npm first.")?;
    let find = |name: &str| {
        env::split_paths(&path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(name))
            .find(|p| p.is_file())
            .with_context(|| {
                format!("Install {name} before running the picker installation check.")
            })
    };
    #[cfg(unix)]
    {
        let bin = home.join("bin");
        fs::create_dir(&bin)?;
        for program in ["npm", "node"] {
            std::os::unix::fs::symlink(find(program)?, bin.join(program))?;
        }
        Ok(vec![
            bin,
            "/usr/bin".into(),
            "/bin".into(),
            "/usr/sbin".into(),
            "/sbin".into(),
        ])
    }
    #[cfg(windows)]
    {
        let _ = home;
        let win = PathBuf::from(env::var_os("SystemRoot").context("Missing SystemRoot.")?);
        Ok(vec![
            find("node.exe")?.parent().unwrap().to_owned(),
            find("npm.cmd")?.parent().unwrap().to_owned(),
            win.join("System32"),
            win,
        ])
    }
}

pub fn check() -> Result<()> {
    ui::build_shell()?;
    let dir = ui::fresh("acp-install-check")?;
    let modules = tempfile::tempdir_in(&dir)?;
    ui::default_bundle(modules.path(), true)?;
    let home = tempfile::tempdir()?;
    let paths = runtime_paths(home.path())?;
    let profile = tempfile::Builder::new()
        .prefix("Fresh ACP ")
        .tempdir_in(&dir)?;
    let agents = profile.path().join("agents");
    ensure!(
        discover_at(&paths, &agents, &[]).is_empty(),
        "Use a Node.js runtime separate from system-wide agent binaries."
    );
    let catalog = Registry::load(&agents)?;
    for id in ["codex", "claude"] {
        ensure!(
            catalog.entry(id).is_some_and(|e| e.can_install()),
            "No {id} package for this platform."
        );
    }
    let mut app = Command::new(ui::executable("shell"));
    app.env_clear();
    for key in [
        "USER",
        "LANG",
        "LC_ALL",
        "TMPDIR",
        "TMP",
        "TEMP",
        "SYSTEMROOT",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_RUNTIME_DIR",
        "XDG_SESSION_TYPE",
        "DBUS_SESSION_BUS_ADDRESS",
        "VK_DRIVER_FILES",
        "LP_NUM_THREADS",
        "WGPU_BACKEND",
    ] {
        if let Some(value) = env::var_os(key) {
            app.env(key, value);
        }
    }
    for key in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
        app.env(key, home.path());
    }
    for (key, sub) in [("CODEX_HOME", ".codex"), ("CLAUDE_CONFIG_DIR", ".claude")] {
        fs::create_dir(home.path().join(sub))?;
        app.env(key, home.path().join(sub));
    }
    println!("First-time adapter installation in {}", dir.display());
    ui::run(
        app.env("PATH", env::join_paths(&paths)?)
            .env("CUTROOM_CHECK_ACP", "install")
            .env("CUTROOM_NATIVE_TEST", "1")
            .env("CUTROOM_DATA_DIR", profile.path())
            .env("CUTROOM_MODULE_DIR", modules.path())
            .args(ui::review_args())
            .arg("--on-demand")
            .arg("--default-check")
            .arg(&dir)
            .arg("--output")
            .arg(dir.join("projects")),
        440,
    )?;
    let data: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
    ensure!(
        data["error"].is_null(),
        "Installation check failed: {}",
        data["error"]
    );
    let shots = &data["shots"];
    ensure!(
        shots["first-agent"]["agent_selection"] == "auto",
        "The fresh profile inherited a provider."
    );
    for (name, shot) in shots.as_object().context("Missing captures.")? {
        ensure!(
            shot["native"] == true
                && shot["light"] == ui::light_review()
                && shot["agent_confirmed"] == false,
            "Unexpected theme, window or consent in {name}."
        );
    }
    let managed = managed_agents(&agents)?;
    ensure!(managed.len() == 2, "Expected two installed providers.");
    for (i, (id, title)) in [("codex", "Codex"), ("claude", "Claude Code")]
        .into_iter()
        .enumerate()
    {
        let entry = catalog.entry(id).unwrap();
        let agent = managed
            .iter()
            .find(|m| m.enabled && m.agent.id == id)
            .context("Missing managed installation.")?;
        ensure!(
            agent.agent.command.starts_with(&agents)
                && discover_at(&paths, &agents, &[])
                    .iter()
                    .any(|d| d.cli.is_none() && d.adapter.as_ref() == Some(&agent.agent)),
            "The {id} adapter was not discovered independently of the provider CLI."
        );
        for stage in ["package", "installed", "connection"] {
            let name = format!("{id}-{stage}");
            let shot = &shots[&name];
            let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
            let visible = |s: &str| ui::has_label(shot, &image, s);
            if stage == "package" {
                ensure!(
                    visible(&format!("{}  ·  {}", entry.name, entry.version))
                        && visible(entry.runtime_hint())
                        && visible("Install"),
                    "Missing package details for {id}."
                );
                continue;
            }
            ensure!(
                shot["agent_selection"] == "codex"
                    && visible(title)
                    && visible("Check connection")
                    && visible("Select"),
                "Unexpected provider selection or missing actions for {id}."
            );
            if stage == "installed" {
                ensure!(
                    visible(&format!(
                        "{} installed. Check the connection, then choose Select.",
                        entry.name
                    )),
                    "Missing installation result for {id}."
                );
            } else {
                let terminal = if cfg!(windows) {
                    "PowerShell"
                } else {
                    "a terminal"
                };
                let commands = shot["labels"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|row| row["text"] == "Copy command")
                    .count();
                ensure!(
                    commands == i + 1
                        && visible("Copy command")
                        && visible(&format!("Run the copied sign-in command in {terminal}."))
                        && visible(&format!(
                            "ACP v1  ·  Adapter {}  ·  Sign in required",
                            entry.version
                        )),
                    "Missing {id} managed sign-in guidance or adapter version."
                );
            }
        }
        println!(
            "{title} {} · installed from the picker · ACP v1 · managed sign-in guidance · consent unchanged",
            entry.version
        );
        manage_agent(&agents, id, AgentAction::Uninstall)?;
        ensure!(
            !agent.agent.command.exists(),
            "Uninstall left {id} in the profile."
        );
    }
    ensure!(
        managed_agents(&agents)?.is_empty(),
        "Unexpected adapter after removal."
    );
    println!("Both disposable installations removed. No prompt sent.");
    Ok(())
}
