//! Parent-side audit. The shell reports process IDs, private profile paths
//! and pane geometry. Window IDs and activation policies come from the OS.
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

use crate::{root, ui};
use anyhow::{Context, Result, ensure};
use craft_adapter::APPS;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[derive(Default, Serialize, Debug)]
struct Sample {
    source: &'static str,
    visible: Vec<(u32, u64)>,
    taskbar: Vec<u32>,
}
impl Sample {
    fn new(source: &'static str) -> Self {
        Self {
            source,
            ..Default::default()
        }
    }
    fn verify(&self, shell: u32, original: &mut Option<u64>) -> Result<()> {
        ensure!(
            self.visible.len() == 1 && self.visible[0].0 == shell,
            "Expected one visible Cutroom window. Observed {self:?}"
        );
        ensure!(
            self.taskbar.is_empty(),
            "An editor has its own Dock/taskbar entry: {self:?}"
        );
        let id = self.visible[0].1;
        ensure!(
            *original.get_or_insert(id) == id,
            "The host window was replaced."
        );
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Stage {
    tab: usize,
    pids: Vec<u32>,
    ports: Vec<u16>,
    profiles: Vec<PathBuf>,
    name: String,
    elapsed_ms: Option<f64>,
    layout_ms: Option<f64>,
    texture_pixels: Option<[u32; 2]>,
}

fn check_ports(ports: &[u16]) -> Result<()> {
    ensure!(
        ports.len() == APPS.len()
            && !ports.contains(&0)
            && ports.iter().collect::<HashSet<_>>().len() == APPS.len(),
        "Expected six independent editor control ports."
    );
    Ok(())
}

#[test]
fn rejects_missing_duplicate_or_unassigned_editor_ports() {
    assert!(check_ports(&[1, 2, 3, 4, 5, 6]).is_ok());
    assert!(check_ports(&[1, 2, 3, 4, 5]).is_err());
    assert!(check_ports(&[1, 2, 3, 2, 5, 6]).is_err());
    assert!(check_ports(&[1, 2, 3, 0, 5, 6]).is_err());
}

fn check_launchers(data: &Path, profiles: &[PathBuf]) -> Result<()> {
    let home = craft_adapter::ModuleHome::isolated(data);
    let base = data.join("editors").canonicalize()?;
    ensure!(profiles.len() == APPS.len(), "Missing editor profiles.");
    for (app, path) in APPS.into_iter().zip(profiles) {
        let path = path.canonicalize()?;
        let versions = path.join("cutroom-versions.json");
        ensure!(
            path.starts_with(&base) && path.ends_with(app.slug()) && !versions.is_symlink(),
            "Expected a private {app:?} launcher profile."
        );
        // Check the installed record independently of the launch command.
        let record = home.record(app)?;
        ensure!(!record.disabled, "Disabled {app:?} editor running.");
        let tag = match record.active {
            module_manager::Source::Managed(version) => {
                ensure!(
                    home.current(app)?.as_ref() == Some(&version),
                    "The {app:?} version changed during use."
                );
                format!("v{}", version.split('+').next().unwrap())
            }
            module_manager::Source::Bundled => module_manager::pins().modules[app.id()].tag.clone(),
            module_manager::Source::Removed => anyhow::bail!("Removed {app:?} editor running."),
        };
        let choice: Value = serde_json::from_slice(&fs::read(versions)?)?;
        ensure!(
            choice == serde_json::json!({"apps":{(app.slug()):{"Pinned":tag}}}),
            "The {app:?} profile did not defer updates to Cutroom for {tag}."
        );
    }
    Ok(())
}

fn observe(dir: &Path, data: &Path, process: &mut std::process::Child) -> Result<Vec<Stage>> {
    let shell = process.id();
    let mut window = None;
    let mut stages = vec![];
    let start = Instant::now();
    loop {
        let n = stages.len();
        let request = dir.join(format!("stage-{n}.json"));
        if request.is_file() {
            let stage: Stage = serde_json::from_slice(&fs::read(request)?)?;
            check_launchers(data, &stage.profiles)?;
            check_ports(&stage.ports)?;
            ensure!(
                stage.pids.len() == APPS.len()
                    && !stage.pids.contains(&shell)
                    && !stage.pids.contains(&0)
                    && stage.pids.iter().collect::<HashSet<_>>().len() == APPS.len(),
                "Expected six independent editors at {}.",
                stage.name
            );
            let mut samples = vec![];
            for _ in 0..3 {
                let sample = platform::sample(shell, &stage.pids)?;
                sample.verify(shell, &mut window)?;
                samples.push(sample);
                std::thread::sleep(Duration::from_millis(20));
            }
            println!(
                "{} · {} · shell {shell}, window {} · 6 editors · no editor windows or Dock/taskbar entries · switch {:?} ms",
                stage.name,
                samples[0].source,
                window.unwrap(),
                stage.elapsed_ms
            );
            if let (Some(ms), Some([w, h])) = (stage.layout_ms, stage.texture_pixels) {
                println!("First frame · {w}×{h} texture · {ms:.2} ms from input through layout");
            }
            project::save_json(&dir.join(format!("observed-{n}.json")), &samples)?;
            stages.push(stage);
        }
        if let Some(code) = process.try_wait()? {
            ensure!(code.success(), "The native window test exited with {code}.");
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(240),
            "The window test timed out."
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(stages)
}

pub fn check() -> Result<()> {
    for app in APPS {
        ensure!(
            app.desktop().is_file(),
            "Build the {} editor with just desktop first.",
            app.slug()
        );
    }
    ui::build_shell()?;
    let dir = ui::fresh("single-window-check")?;
    let (project, _) = render_farm::import(
        &root().join("fixtures/launch-demo"),
        &dir,
        "mock",
        &render_farm::Queue::default(),
    )?;
    let mut shell = Command::new(ui::executable("shell"));
    shell.env("CUTROOM_DATA_DIR", dir.join("profile"));
    audit(shell, &dir, &project.root)
}

/// Share the exact OS observations, input, rendering and timing assertions
/// between the development shell and an installed production application.
pub fn audit(mut shell: Command, dir: &Path, project: &Path) -> Result<()> {
    println!("Checking {} in {}", craft_host::BACKEND, dir.display());
    let profile = shell
        .get_envs()
        .find(|(k, _)| *k == "CUTROOM_DATA_DIR")
        .and_then(|(_, v)| v)
        .map(PathBuf::from)
        .context("Choose a temporary data directory for the window check.")?;
    let mut process = shell
        .args(ui::review_args())
        .env_remove("CUTROOM_PANE_PICKER")
        .env_remove("CUTROOM_IDLE_MINUTES")
        .arg("--pro")
        .arg("--single-window-check")
        .arg(dir)
        .arg(project)
        .spawn()?;
    let observed = observe(dir, &profile, &mut process);
    if observed.is_err() {
        let _ = process.kill();
        let _ = process.wait();
    }
    let stages = observed?;
    let data: Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
    ensure!(
        data["error"].is_null(),
        "Window test stopped: {}",
        data["error"]
    );
    #[cfg(target_os = "macos")]
    ensure!(
        data["owned_sheet"] == true,
        "Missing native file sheet ownership check."
    );
    let checking = image::open(dir.join("checking.png"))?.to_rgb8();
    ensure!(
        ui::has_label(&data["shots"]["checking"], &checking, "Checking documents")
            && ui::has_label(&data["shots"]["checking"], &checking, "Cancel"),
        "Missing document guard during clean reopen."
    );
    let expected = [
        "studio",
        "video",
        "motion",
        "photo",
        "sound",
        "vector",
        "animation",
        "returned",
        "resized",
        "recovered",
    ];
    ensure!(
        stages.iter().map(|s| s.name.as_str()).eq(expected),
        "Missing window samples."
    );
    let before: Vec<u32> = serde_json::from_value(data["before_reopen"].clone())?;
    check_ports(&serde_json::from_value::<Vec<u16>>(
        data["before_ports"].clone(),
    )?)?;
    ensure!(
        before.len() == APPS.len() && before.iter().all(|pid| !stages[0].pids.contains(pid)),
        "The clean project did not reopen all editors automatically."
    );
    let mut seen = HashSet::new();
    for (i, stage) in stages.iter().enumerate() {
        let shot = &data["shots"][&stage.name];
        ensure!(
            stage.tab == if i <= 6 { i } else { 1 } && shot["tab"] == stage.tab,
            "Wrong persona."
        );
        if (1..=7).contains(&i) {
            ensure!(
                stage
                    .elapsed_ms
                    .is_some_and(|ms| (0.0..100.0).contains(&ms)),
                "The {} workspace took {:?} ms to switch.",
                stage.name,
                stage.elapsed_ms
            );
        }
        if i < 9 {
            ensure!(
                stage.ports == stages[0].ports,
                "An editor changed control port during a tab switch."
            );
            ensure!(
                stage.pids == stages[0].pids,
                "An editor restarted during a tab switch."
            );
        }
        if stage.tab == 0 {
            continue;
        }
        ensure!(shot["full"] == true, "Missing editor pane.");
        let bounds: [u32; 4] = serde_json::from_value(shot["pane_pixels"].clone())?;
        let image = image::open(dir.join(format!("{}.png", stage.name)))?.to_rgb8();
        ensure!(
            bounds[2] <= image.width()
                && bounds[3] <= image.height()
                && bounds[2] > bounds[0] + 600
                && bounds[3] > bounds[1] + 400
                && ui::contrast(&image, bounds) > 100,
            "Empty {} pane.",
            stage.name
        );
        if (1..=7).contains(&i) {
            // A full-window texture squeezed into a narrower pane can meet
            // the deadline while visibly jumping when the next frame arrives.
            let expected = [bounds[2] - bounds[0], bounds[3] - bounds[1]];
            ensure!(
                stage.texture_pixels.is_some_and(|size| size
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 2)),
                "The first {} texture was {:?}, expected {:?} pane pixels.",
                stage.name,
                stage.texture_pixels,
                expected
            );
        }
        let pixels: Vec<_> = (bounds[1]..bounds[3])
            .step_by(13)
            .flat_map(|y| (bounds[0]..bounds[2]).step_by(13).map(move |x| (x, y)))
            .map(|(x, y)| image.get_pixel(x, y).0)
            .collect();
        ensure!(
            pixels.iter().collect::<HashSet<_>>().len() > 20,
            "Flat pane."
        );
        if i <= 6 {
            ensure!(seen.insert(pixels), "An editor displayed the previous tab.");
        }
    }
    ensure!(
        stages[9].pids[0] != stages[8].pids[0] && stages[9].pids[1..] == stages[8].pids[1..],
        "Crash recovery should replace only Video."
    );
    ensure!(
        stages[9].ports[1..] == stages[8].ports[1..],
        "Recovery replaced another editor's connection."
    );
    ensure!(
        data["shots"]["resized"]["pane_pixels"] != data["shots"]["returned"]["pane_pixels"],
        "Resize was not presented."
    );
    let checks = data["pane_checks"]
        .as_array()
        .context("Missing routed input evidence.")?;
    ensure!(
        checks
            .iter()
            .map(|v| v["tool"].as_str().unwrap_or_default())
            .eq(["Selection", "Razor", "Selection"]),
        "The actual editor missed pointer or keyboard input."
    );
    println!(
        "Passed · one native window · six live GPU surfaces · six private version pins · routed pointer and key · resize · crash and restart"
    );
    Ok(())
}

#[test]
fn checks_private_profile_and_active_release_at_every_workspace() -> Result<()> {
    use module_manager::{App, ModuleHome, Record, Source};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let home = ModuleHome::isolated(root);
    let profiles = APPS.map(|app| root.join("editors/project id").join(app.slug()));
    for (app, path) in APPS.into_iter().zip(&profiles) {
        fs::create_dir_all(path)?;
        let tag = &module_manager::pins().modules[app.id()].tag;
        project::save_json(
            &path.join("cutroom-versions.json"),
            &serde_json::json!({"apps":{(app.slug()):{"Pinned":tag}}}),
        )?;
    }
    check_launchers(root, &profiles)?;
    assert!(check_launchers(root, &profiles[1..]).is_err());
    let app = App::Vector;
    let mut wrong = profiles.clone();
    wrong.swap(4, 1);
    assert!(check_launchers(root, &wrong).is_err());
    let mut outside = profiles.clone();
    outside[4] = root.join(app.slug());
    fs::create_dir(&outside[4])?;
    let choice = profiles[4].join("cutroom-versions.json");
    fs::copy(&choice, outside[4].join("cutroom-versions.json"))?;
    assert!(check_launchers(root, &outside).is_err());
    let version = "7.9.0+cutroom.42";
    let current = home.folder(app).join("current");
    fs::create_dir_all(home.folder(app))?;
    fs::create_dir_all(home.metadata(app).parent().unwrap())?;
    let mut record = Record {
        active: Source::Managed(version.into()),
        ..Record::default()
    };
    project::save_json(&home.metadata(app), &record)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(version, &current)?;
    #[cfg(not(unix))]
    fs::write(&current, version)?;
    assert!(check_launchers(root, &profiles).is_err());
    project::save_json(
        &choice,
        &serde_json::json!({"apps":{"vectorcraft":"Stable"}}),
    )?;
    assert!(check_launchers(root, &profiles).is_err());
    project::save_json(
        &choice,
        &serde_json::json!({"apps":{"vectorcraft":{"Pinned":"v7.9.0"}}}),
    )?;
    check_launchers(root, &profiles)?;
    record.disabled = true;
    project::save_json(&home.metadata(app), &record)?;
    assert!(check_launchers(root, &profiles).is_err());
    record.disabled = false;
    project::save_json(&home.metadata(app), &record)?;
    fs::remove_file(current)?;
    assert!(check_launchers(root, &profiles).is_err());
    Ok(())
}

#[test]
fn rejects_floating_windows_taskbar_entries_and_replaced_hosts() {
    let mut sample = Sample::new("test");
    let mut id = None;
    assert!(sample.verify(55, &mut id).is_err());
    sample.visible.push((55, 1));
    sample.verify(55, &mut id).unwrap();
    sample.visible.push((66, 2));
    assert!(sample.verify(55, &mut id).is_err());
    sample.visible.pop();
    sample.taskbar.push(66);
    assert!(sample.verify(55, &mut id).is_err());
    sample.taskbar.clear();
    sample.visible[0].1 = 3;
    assert!(sample.verify(55, &mut id).is_err());
}
