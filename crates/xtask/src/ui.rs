//! Validate a live eframe window and the project it authored.
use crate::{root, verify};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

pub fn executable(name: &str) -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("target"));
    target
        .join("release")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}
pub fn build_shell() -> Result<()> {
    ensure!(
        Command::new("cargo")
            // Integration fixtures are signed by the checked-in developer
            // key. Never point a smoke test at the production channel.
            .env_remove("CUTROOM_INDEX_PUBLIC_KEY")
            .env_remove("CUTROOM_INDEX_URL")
            .args([
                "build",
                "--release",
                "--features",
                "shell/gpu-tests,shell/translations",
                "-p",
                "shell",
                "-p",
                "media-brain",
                "-p",
                "mcp-hub",
                "-p",
                "mock-agent"
            ])
            .status()?
            .success(),
        "The desktop build failed."
    );
    Ok(())
}
/// Run a second pass through the same inputs and assertions, with both
/// directions of the color-mode change. Reopen always uses the saved mode.
pub fn light_review() -> bool {
    std::env::var_os("CUTROOM_REVIEW_LIGHT").is_some()
}
pub fn review_args() -> Option<&'static str> {
    light_review().then_some("--light")
}
pub fn run(cmd: &mut Command, seconds: u64) -> Result<()> {
    let mut process = cmd.spawn()?;
    let start = Instant::now();
    loop {
        if let Some(code) = process.try_wait()? {
            ensure!(code.success(), "The application exited with {code}.");
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            let _ = process.kill();
            let _ = process.wait();
            anyhow::bail!("The application did not finish the requested checks within {seconds}s.")
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
pub fn fresh(name: &str) -> Result<PathBuf> {
    let parent = root().join("out").join(name);
    fs::create_dir_all(&parent)?;
    Ok(tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(&parent)?
        .keep())
}
pub fn default_bundle(dir: &Path, desktop: bool) -> Result<()> {
    for app in [craft_adapter::App::Video, craft_adapter::App::Motion] {
        let bin = dir.join(app.id()).join("bin");
        fs::create_dir_all(&bin)?;
        for cli in [true, false] {
            if !cli && !desktop {
                continue;
            }
            let file = app.executable(cli);
            let src = root().join("third_party/bin").join(&file);
            if fs::hard_link(&src, bin.join(&file)).is_err() {
                fs::copy(src, bin.join(file))?;
            }
        }
    }
    Ok(())
}
pub fn smoke() -> Result<()> {
    build_shell()?;
    let dir = fresh("ui-smoke")?;
    println!("Native GPU screenshots in {}", dir.display());
    ensure!(
        Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-i",
                "fixtures/launch-demo/intro.mp4",
                "-vn",
                "-ar",
                "48000",
                "-ac",
                "1",
                "-c:a",
                "pcm_s16le"
            ])
            .arg(dir.join("synthetic-test.wav"))
            .status()?
            .success(),
        "Could not extract the offline synthetic narration fixture."
    );
    let first = dir.join("defaults");
    fs::create_dir_all(&first)?;
    let modules = tempfile::tempdir_in(&first)?;
    default_bundle(modules.path(), true)?;
    run(
        Command::new(executable("shell"))
            .args(review_args())
            .arg("--on-demand")
            .env("CUTROOM_DATA_DIR", first.join("profile"))
            .env("CUTROOM_MODULE_DIR", modules.path())
            .env_remove("CUTROOM_CLI_DIR")
            .arg("--default-check")
            .arg(&first)
            .arg("--output")
            .arg(first.join("projects")),
        60,
    )?;
    let data: Value = serde_json::from_slice(&fs::read(first.join("smoke.json"))?)?;
    ensure!(
        data["error"].is_null(),
        "First run failed: {}",
        data["error"]
    );
    for (name, expected) in [
        (
            "first-run",
            &[
                "Start an edit",
                "Drop your footage here",
                "Choose files",
                "Try demo",
                "Your tools",
                "Included",
                "Photo",
                "Sound",
                "Vector",
                "Animation",
                "Install",
                "Recommended",
                "Optional",
                "Done",
            ][..],
        ),
        (
            "bundled",
            &["Studio", "Video", "Motion", "Start an edit"][..],
        ),
        ("bundled-motion", &["Motion graphics", "Compositions"][..]),
    ] {
        let image = image::open(first.join(format!("{name}.png")))?.to_rgb8();
        let shot = &data["shots"][name];
        ensure!(
            shot["available"] == serde_json::json!([0, 1, 2]),
            "Wrong first-run modules."
        );
        for label in expected {
            ensure!(has_label(shot, &image, label), "Missing {label} in {name}.");
        }
        if name != "first-run" {
            for label in ["Photo", "Sound", "Vector", "Animation"] {
                ensure!(
                    !has_label(shot, &image, label),
                    "Unavailable editor tab shown in {name}."
                );
            }
        }
    }
    ensure!(
        first.join("profile/modules-offered").is_file(),
        "First-run offer was not saved."
    );
    let picker = &data["shots"]["first-agent"];
    let picker_image = image::open(first.join("first-agent.png"))?.to_rgb8();
    ensure!(
        has_label(picker, &picker_image, "Offline auto-edit (no AI)")
            && has_label(picker, &picker_image, "Add agent")
            && !picker["labels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["text"]
                    .as_str()
                    .is_some_and(|text| text.contains("Scripted agent")))
            && picker["agent_confirmed"] == false
            && picker["agent_selection"] == picker["first_adapter"].as_str().unwrap_or("auto"),
        "The picker lost setup, selected a scripted provider or skipped consent."
    );
    if picker["first_adapter"].is_null() {
        ensure!(
            has_label(
                picker,
                &picker_image,
                "Choose Add agent to install an ACP adapter. Sign in through its CLI, then select the agent here."
            ),
            "No-agent setup instructions were missing."
        );
    }
    let preference: String = serde_json::from_slice(&fs::read(first.join("profile/agent.json"))?)?;
    ensure!(
        preference == "rules"
            && data["shots"]["offline-choice"]["agent_selection"] == "rules"
            && data["shots"]["offline-choice"]["agent_confirmed"] == true,
        "The offline editor choice was not saved on this computer."
    );
    println!(
        "Agent setup · first detected adapter or guidance · explicit offline selection · test peer absent"
    );
    let sample = image::open(first.join("demo-ready.png"))?.to_rgb8();
    ensure!(
        has_label(&data["shots"]["demo-ready"], &sample, "Your footage")
            && first
                .join("projects/launch-demo.cutroom/index.sqlite")
                .is_file(),
        "The Try demo action did not index the sample project."
    );
    println!("First run · Photo and Sound offered, Video and Motion enabled, sample indexed");
    run(
        Command::new(executable("shell"))
            .args(review_args())
            .arg("--on-demand")
            .env("CUTROOM_DATA_DIR", dir.join("profile"))
            .env_remove("CUTROOM_IDLE_MINUTES")
            .env(
                "CUTROOM_INDEX_URL",
                url::Url::from_file_path(root().join("modules/index.json"))
                    .map_err(|_| anyhow::anyhow!("The local catalog has no file URL."))?
                    .as_str(),
            )
            .arg("--smoke")
            .arg(&dir)
            .arg("--output")
            .arg(dir.join("projects")),
        450,
    )?;
    check(&dir)?;
    let report: Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
    let project = PathBuf::from(
        report["project"]
            .as_str()
            .context("The project was not saved.")?,
    );
    let movie = project.join("renders/final/v1.mp4");
    let original = media_brain::hash(&movie)?;
    let reopen = first.join("reopen");
    fs::create_dir_all(&reopen)?;
    run(
        Command::new(executable("shell"))
            .arg("--on-demand")
            .env("CUTROOM_DATA_DIR", first.join("profile"))
            .env("CUTROOM_MODULE_DIR", modules.path())
            .env_remove("CUTROOM_CLI_DIR")
            .arg("--default-check")
            .arg(&reopen)
            .arg(&project),
        90,
    )?;
    let data: Value = serde_json::from_slice(&fs::read(reopen.join("smoke.json"))?)?;
    ensure!(
        data["error"].is_null(),
        "Opening the project failed: {}",
        data["error"]
    );
    let image = image::open(reopen.join("reopen.png"))?.to_rgb8();
    for label in [
        "Install Photo to edit these covers",
        "Install Sound to edit this mix",
        "Keep viewing",
    ] {
        ensure!(
            has_label(&data["shots"]["reopen"], &image, label),
            "Missing {label} on reopen."
        );
    }
    let saved: Value = serde_json::from_slice(&fs::read(first.join("profile/appearance.json"))?)?;
    let speech: media_brain::Speech =
        serde_json::from_slice(&fs::read(first.join("profile/speech.json"))?)?;
    ensure!(
        speech == media_brain::Speech::Sidecars
            && data["shots"]["playback"]["speech"] == "sidecars"
            && data["shots"]["playback"]["project_speech"] == "english"
            && data["shots"]["recent-open"]["project_speech"] == "sidecars",
        "A saved project did not retain its own speech mode."
    );
    let panels: Value = serde_json::from_slice(&fs::read(first.join("profile/panels.json"))?)?;
    ensure!(
        panels[2]["edges"][0] == "left"
            && panels[0]["edges"][0] == "right"
            && panels[0] == data["shots"]["playback"]["panels"]
            && panels[2]["groups"][0]["open"] == false,
        "Motion panel placement changed the Studio layout or failed to persist."
    );
    let layout: Value = serde_json::from_slice(&fs::read(first.join("profile/layout.json"))?)?;
    ensure!(
        layout == serde_json::json!({"pro":true, "panel_hidden":true})
            && data["shots"]["playback"]["panel"] == false
            && data["shots"]["playback"]["pro"] == true,
        "The workspace layout was not retained on relaunch."
    );
    ensure!(
        saved
            == serde_json::json!({"accent":"violet", "light":!light_review(),"reduced_motion":false})
            && data["shots"]["playback"]["accent"] == "violet"
            && data["shots"]["playback"]["light"] == !light_review(),
        "Appearance was not retained on relaunch."
    );
    let playback = image::open(reopen.join("playback.png"))?.to_rgb8();
    ensure!(
        has_label(&data["shots"]["playback"], &playback, "Review cuts")
            && contrast(&playback, [250, 550, 730, 895]) > 300
            && original == media_brain::hash(&movie)?,
        "The delivered project did not stay playable."
    );
    println!(
        "Reopened with only the default editors · prompted to add Photo and Sound, kept both previews visible and the movie unchanged"
    );
    let sample = first.join("projects/launch-demo.cutroom").canonicalize()?;
    let projects = image::open(reopen.join("recent-projects.png"))?.to_rgb8();
    for label in [
        "Projects",
        "Show folder",
        "Save new projects to",
        "Change folder",
        "Existing projects stay where they are.",
        "Recent projects",
        "Reopen",
        "Clear list",
    ] {
        ensure!(
            has_label(&data["shots"]["recent-projects"], &projects, label),
            "Project switcher is missing {label}."
        );
    }
    let back = image::open(reopen.join("recent-open.png"))?.to_rgb8();
    let clear = image::open(reopen.join("recent-empty.png"))?.to_rgb8();
    ensure!(
        has_label(&data["shots"]["recent-open"], &back, "Your footage")
            && data["project"] == sample.to_string_lossy().as_ref()
            && data["shots"]["recent-open"]["editor_processes"] == 0
            && has_label(
                &data["shots"]["recent-empty"],
                &clear,
                "Other edits you open on this device will appear here."
            )
            && serde_json::from_slice::<Vec<PathBuf>>(&fs::read(
                first.join("profile/recent.json")
            )?)?
            .is_empty()
            && sample.join("index.sqlite").is_file()
            && original == media_brain::hash(&movie)?,
        "Reopening or clearing recent projects affected the wrong edit."
    );
    println!(
        "Recent projects · opened the original demo after relaunch and cleared the list without deleting either edit"
    );
    Ok(())
}
pub fn contrast(image: &RgbImage, [x0, y0, x1, y1]: [u32; 4]) -> u16 {
    let (mut min, mut max) = (765u16, 0u16);
    for y in y0..y1.min(image.height()) {
        for x in x0..x1.min(image.width()) {
            let value = image.get_pixel(x, y).0.into_iter().map(u16::from).sum();
            min = min.min(value);
            max = max.max(value);
        }
    }
    max.saturating_sub(min)
}
pub fn has_label(shot: &Value, image: &RgbImage, expected: &str) -> bool {
    let scale = shot["scale"].as_f64().unwrap_or_default();
    shot["labels"].as_array().is_some_and(|labels| {
        labels.iter().any(|entry| {
            if entry["text"] != expected {
                return false;
            }
            let r = std::array::from_fn(|i| {
                (entry["rect"][i].as_f64().unwrap_or_default() * scale).round() as u32
            });
            r[2] <= image.width() && r[3] <= image.height() && contrast(image, r) > 90
        })
    })
}
const SHOTS: &[(&str, u8, u8, &[&str])] = &[
    (
        "welcome",
        0,
        0,
        &[
            "Start an edit",
            "Drop your footage here",
            "Choose files",
            "Choose folder",
            "Save to · projects",
            "Try demo",
        ],
    ),
    (
        "save-location",
        0,
        0,
        &[
            "Projects",
            "Save new projects to",
            "Change folder",
            "Existing projects stay where they are.",
        ],
    ),
    (
        "studio",
        0,
        0,
        &["Drop", "Brief", "Versions", "Review", "Start an edit"],
    ),
    (
        "video",
        1,
        0,
        &["Timeline", "Video timeline", "Find a take"],
    ),
    (
        "motion",
        2,
        0,
        &["Compositions", "Motion graphics", "Missing shots"],
    ),
    (
        "photo",
        3,
        0,
        &["Photo covers", "Apply brand kit", "Thumbnails (3)"],
    ),
    ("sound", 4, 0, &["Sound mix", "Check levels", "Duck music"]),
    ("vector", 5, 0, &["Vector artwork", "Artwork", "Logo"]),
    (
        "animation",
        6,
        0,
        &["Animation scenes", "Scenes", "Keyframes"],
    ),
    (
        "modules",
        0,
        0,
        &[
            "Modules",
            "Editors",
            "Agents",
            "Manage",
            "Done",
            "Installed",
            "Latest",
            "Refresh",
        ],
    ),
    (
        "manage",
        0,
        0,
        &[
            "Modules",
            "Update",
            "Disable",
            "Reinstall",
            "Uninstall",
            "Delete",
        ],
    ),
    (
        "session-settings",
        0,
        0,
        &[
            "Performance",
            "No editors running",
            "After 10 sec",
            "After 15 min",
            "Keep open",
        ],
    ),
    (
        "agent-store",
        0,
        0,
        &["Modules", "Editors", "Agents", "Add agent"],
    ),
    (
        "updates",
        0,
        0,
        &["Modules", "Updates", "Check for updates", "Offline catalog"],
    ),
    (
        "verified-updates",
        0,
        0,
        &["Updates", "Signature verified", "Offline catalog"],
    ),
    (
        "sources",
        1,
        0,
        &[
            "Source",
            "Project media",
            "Video timeline",
            "Continue to brief",
        ],
    ),
    ("enabled", 0, 3, &["Review cuts", "Open in Video"]),
    ("light", 0, 0, &["Start an edit", "Drop your footage here"]),
    (
        "footage",
        0,
        0,
        &[
            "Your footage",
            "11 files",
            "Hide flagged",
            "Line 4 needs a shot",
            "Continue to brief",
        ],
    ),
    (
        "brief",
        0,
        1,
        &[
            "Set the brief",
            "Product launch",
            "Cut on beats",
            "Plan versions",
        ],
    ),
    (
        "versions",
        0,
        2,
        &[
            "Storyboards",
            "5 versions",
            "Approve and preview",
            "V1",
            "V5",
        ],
    ),
    (
        "review",
        0,
        3,
        &["Review cuts", "Compare", "Add comment", "Choose export"],
    ),
    ("export", 0, 4, &["Export your cuts", "Export movies"]),
    (
        "finished",
        0,
        4,
        &["Your exports are ready", "Show exports"],
    ),
];
pub fn check(dir: &Path) -> Result<()> {
    let report: Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
    ensure!(
        report["error"].is_null(),
        "The shell reported {}",
        report["error"]
    );
    ensure!(report["agent"] == "mock", "Expected a scripted ACP run.");
    ensure!(
        report["shots"]["session-settings"]["sessions"] == "soon"
            && report["shots"]["session-settings"]["editor_processes"] == 0
            && serde_json::from_slice::<Value>(&fs::read(dir.join("profile/sessions.json"))?)?
                == "soon",
        "The session setting did not persist."
    );
    let mut distinct = HashSet::new();
    for &(name, tab, step, expected) in SHOTS {
        let shot = &report["shots"][name];
        let path = dir.join(format!("{name}.png"));
        let image = image::open(&path)?.to_rgb8();
        let (w, h) = image.dimensions();
        ensure!(
            w >= 960
                && h >= 640
                && contrast(&image, [w / 10, h / 5, w * 7 / 10, h * 9 / 10]) > 150
                && contrast(&image, [0, 0, w, h / 8]) > 150,
            "Blank or clipped {name} capture."
        );
        ensure!(
            distinct.insert(media_brain::hash(&path)?),
            "Duplicate capture on {name}."
        );
        ensure!(
            shot["tab"] == tab
                && shot["step"] == step
                && shot["light"] == ((name == "light") != light_review()),
            "Failed to navigate to {name}."
        );
        let pro = matches!(
            name,
            "studio"
                | "video"
                | "motion"
                | "photo"
                | "sound"
                | "vector"
                | "animation"
                | "modules"
                | "manage"
                | "session-settings"
                | "agent-store"
                | "updates"
                | "verified-updates"
                | "sources"
                | "enabled"
        );
        ensure!(shot["pro"] == pro, "Mode switch failed at {name}.");
        let mut labels = vec![
            "Studio",
            "Export",
            "Agent",
            "Scripted agent",
            "Simple",
            "Pro",
        ];
        if pro {
            labels.extend([
                "Video",
                "Motion",
                "Photo",
                "Sound",
                "Vector",
                "Animation",
                "Live",
            ]);
        } else {
            ensure!(
                !has_label(shot, &image, "Video"),
                "Pro tabs visible in Simple mode."
            );
        }
        labels.extend_from_slice(expected);
        for text in labels {
            ensure!(
                has_label(shot, &image, text),
                "Missing visible text {text:?} in {name}.png."
            );
        }
        println!(
            "{name:10} {w}×{h}  tab {}  studio step {}  labels and pixels checked",
            tab + 1,
            step + 1
        );
    }
    let shots = &report["shots"];
    for (name, enabled, labels) in [
        (
            "delete-editor",
            true,
            &["Uninstall Video?", "Confirm uninstall", "Cancel"][..],
        ),
        (
            "editor-removed",
            false,
            &["Removed", "Reinstall", "Included build"][..],
        ),
        (
            "editor-reinstalled",
            true,
            &["Included", "Disable", "Delete"][..],
        ),
        ("editor-off", false, &["Disabled", "Enable"][..]),
        ("editor-on", true, &["Included", "Disable"][..]),
    ] {
        let shot = &shots[name];
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        let expected = if enabled {
            serde_json::json!([0, 1, 2, 3, 4, 5, 6])
        } else {
            serde_json::json!([0, 2, 3, 4, 5, 6])
        };
        ensure!(
            shot["available"] == expected && shot["light"] == light_review(),
            "Wrong editor availability or appearance in {name}."
        );
        for text in labels {
            ensure!(
                has_label(shot, &image, text),
                "Missing editor status {text} in {name}."
            );
        }
    }
    check_inventory(dir, shots)?;
    check_interaction(dir, shots)?;
    check_chat(dir, shots)?;
    check_appearance(dir, shots)?;
    check_workflow(dir, shots)?;
    check_boards(dir, shots)?;
    check_review(dir, shots)?;
    check_creative(dir, shots)?;
    check_exports(dir, shots)?;
    check_narration(dir, shots)?;
    for name in ["disabled", "needs"] {
        let shot = &shots[name];
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        ensure!(
            shot["available"] == serde_json::json!([0, 2, 3, 4, 5, 6])
                && !has_label(shot, &image, "Video")
                && has_label(shot, &image, "Review cuts")
                && has_label(shot, &image, "Open in Video"),
            "Disabled editor still shown or review inaccessible."
        );
        if name == "needs" {
            for text in [
                "Editors needed for this project",
                "Enable Video to edit the timeline",
                "Keep viewing",
            ] {
                ensure!(
                    has_label(shot, &image, text),
                    "Missing project prompt {text}"
                );
            }
        }
    }
    ensure!(
        shots["enabled"]["available"] == serde_json::json!([0, 1, 2, 3, 4, 5, 6]),
        "Editor did not return."
    );
    ensure!(
        shots["footage"]["media"] == 11
            && shots["footage"]["missing"] == serde_json::json!([4])
            && shots["versions"]["plans"] == 5
            && shots["review"]["approved"] == true
            && shots["finished"]["exported"] == true,
        "Incomplete Studio workflow."
    );
    println!(
        "First UI frame in {:.2} ms",
        report["first_frame_ms"]
            .as_f64()
            .context("Missing startup time.")?
    );
    for key in ["index_frames_ms", "integration_cpu_ms"] {
        let times = report[key]
            .as_array()
            .context("Missing indexing timings.")?;
        let slowest = times
            .iter()
            .map(|v| v.as_f64().unwrap_or(f64::INFINITY))
            .fold(0.0f64, f64::max);
        println!("{key}  {} frames, max {slowest:.3} ms", times.len());
        ensure!(
            times.len() >= 3 && slowest > 0. && slowest < 16.,
            "Frame budget exceeded or no indexer activity."
        );
    }
    let project = Path::new(report["project"].as_str().context("No project.")?).canonicalize()?;
    ensure!(
        project.starts_with(dir.join("projects")),
        "This project was not made by this run."
    );
    verify::verify(&project)
}
fn check_inventory(dir: &Path, shots: &Value) -> Result<()> {
    for name in ["modules", "manage", "compact-manage"] {
        let shot = &shots[name];
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        let labels = shot["labels"].as_array().context("Missing editor labels")?;
        let header = |title: &str| -> Result<[f32; 4]> {
            ensure!(
                has_label(shot, &image, title),
                "Invisible {title} in {name}."
            );
            let v = labels
                .iter()
                .find(|v| v["text"] == title)
                .context("Missing heading")?;
            Ok(serde_json::from_value(v["rect"].clone())?)
        };
        let editor = header("Editor")?;
        let installed = header("Installed")?;
        let latest = header("Latest")?;
        ensure!(
            editor[2] + 50. < installed[0] && installed[2] + 50. < latest[0],
            "Editor column headings are crowded in {name}."
        );
        if name == "compact-manage" {
            let width = image.width() as f64 / shot["scale"].as_f64().context("Missing scale")?;
            ensure!(
                (width - 980.).abs() < 2.
                    && shot["light"] == light_review()
                    && has_label(shot, &image, "Delete")
                    && has_label(shot, &image, "Reinstall"),
                "Missing narrow editor management controls."
            );
        }
        for app in craft_adapter::APPS {
            let title = format!("{app:?}");
            let row = labels
                .iter()
                .find(|l| {
                    l["text"] == title
                        && l["rect"][1].as_f64().is_some_and(|y| y > editor[3] as f64)
                })
                .with_context(|| format!("No visible {app:?} in {name}"))?;
            let rect: [f32; 4] = serde_json::from_value(row["rect"].clone())?;
            ensure!(
                (rect[0] - editor[0]).abs() <= 3.,
                "Misaligned {app:?} in {name}"
            );
            if app == craft_adapter::App::Animation {
                let footer = labels
                    .iter()
                    .find(|l| {
                        l["text"]
                            .as_str()
                            .is_some_and(|s| s.starts_with("Switch an editor off"))
                    })
                    .context("Missing editor management guidance")?;
                ensure!(
                    rect[3] as f64 + 18. <= footer["rect"][1].as_f64().unwrap_or_default(),
                    "Last editor status clipped in {name}."
                );
            }
            for col in [installed, latest] {
                ensure!(
                    labels.iter().any(|entry| {
                        entry["text"]
                            .as_str()
                            .is_some_and(|s| s.contains("+cutroom."))
                            && entry["rect"][0]
                                .as_f64()
                                .is_some_and(|x| (x - col[0] as f64).abs() <= 3.)
                            && entry["rect"][1]
                                .as_f64()
                                .is_some_and(|y| (y - rect[1] as f64).abs() <= 4.)
                    }),
                    "Version columns are out of alignment for {app:?} in {name}."
                );
            }
        }
    }
    println!("Editor names, installed and available versions align at 980 and 1300 pt.");
    Ok(())
}

fn check_interaction(dir: &Path, shots: &Value) -> Result<()> {
    for (name, task) in [
        ("indexing", "Index"),
        ("rendering", "Render"),
        ("exporting", "Export"),
    ] {
        ensure!(shots[name]["task"] == task, "Missed active {task} task");
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        ensure!(
            has_label(&shots[name], &image, "Stop"),
            "Missing Stop during {task}"
        );
    }
    for (name, expected) in [
        ("indexing", &["Indexing footage", "Stop"][..]),
        (
            "sound-settings",
            &["Music under dialogue", "Lower music under speech", "Done"][..],
        ),
        ("export", &["Framing guide", "Delivery"][..]),
        (
            "menu-file",
            &[
                "File",
                "Edit",
                "View",
                "Window",
                "Help",
                "Open project…",
                "Quit Cutroom",
            ][..],
        ),
        ("menu-edit", &["Undo edit", "Redo edit", "Edit script…"][..]),
        (
            "menu-view",
            &["Light theme", "Simple mode", "Pro mode", "Appearance…"][..],
        ),
        (
            "menu-window",
            &["Dock agent left", "Manage modules…", "Minimize"][..],
        ),
        (
            "menu-help",
            &["Keyboard shortcuts", "Choose an agent…", "About Cutroom"][..],
        ),
        (
            "shortcuts",
            &[
                "Keyboard shortcuts",
                "Play or pause preview",
                "Edit",
                "Window",
                "Help",
                "Done",
            ][..],
        ),
        ("about", &["About", "Appearance", "Updates"][..]),
        (
            "choose-agent",
            &["Choose an agent", "On this computer", "Add agent"][..],
        ),
        ("project-dock", &["Project files", "Add files"][..]),
        (
            "split-docks",
            &["Project files", "Agent", "Current task"][..],
        ),
        ("wide-dock", &["Project files", "Agent", "Current task"][..]),
        ("activity-dock", &["Project files", "Project activity"][..]),
        ("collapsed-dock", &["Project files", "Choose files"][..]),
        ("restored-dock", &["Project files", "Current task"][..]),
        (
            "reduced",
            &["Reduce motion", "Appearance", "Reset layout"][..],
        ),
        (
            "footage",
            &["Bins", "Clips", "Duration", "Selected clip"][..],
        ),
        ("talking-heads", &["3 shown", "demo.mp4", "intro.mp4"][..]),
        (
            "selected-take",
            &["Transcript", "00:06.00", "intro.mp4"][..],
        ),
        ("unflagged", &["1 shown", "Show flagged", "intro.mp4"][..]),
    ] {
        let pixels = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        for label in expected {
            ensure!(
                has_label(&shots[name], &pixels, label),
                "Missing {label:?} in {name}"
            );
        }
        ensure!(
            shots[name]["light"] == light_review(),
            "Color mode changed during {name}"
        );
    }
    for name in ["compact", "studio", "welcome"] {
        let labels = shots[name]["labels"]
            .as_array()
            .context("Missing painted labels")?;
        let y = |name: &str, n: usize| {
            labels
                .iter()
                .find(|v| v["text"] == name)
                .and_then(|v| v["rect"][n].as_f64())
                .context("Missing import control")
        };
        ensure!(
            y("Choose folder", 3)? + 8. < y("Save to · projects", 1)?
                && y("Save to · projects", 3)? + 8. < y("Try a sample project", 1)?
                && y("Try demo", 3)? + 8. < y("Recent projects", 1)?,
            "Import controls overlap in {name}"
        );
    }
    ensure!(
        shots["selected-take"]["clip"] == "intro.mp4"
            && shots["unflagged"]["clean"] == true
            && shots["talking-heads"]["bin"] == "talking_head"
            && shots["sources"]["clean"] == false
            && shots["sources"]["bin"].is_null(),
        "Clip selection or filtering failed"
    );
    ensure!(
        shots["project-dock"]["panels"]["groups"][1]["tab"] == "project"
            && shots["split-docks"]["panels"]["edges"]
                == serde_json::json!(["right", "left", "right"])
            && shots["wide-dock"]["panels"]["groups"][0]["width"] == 318
            && shots["activity-dock"]["panels"]["groups"][1]["tab"] == "activity"
            && shots["collapsed-dock"]["panel"] == false
            && shots["restored-dock"]["panel"] == true
            && shots["hidden-agent"]["panel"] == false
            && shots["hidden-agent"]["reduced_motion"] == true
            && shots["studio"]["reduced_motion"] == false
            && shots["studio"]["panels"] == shots["welcome"]["panels"],
        "Docking, resizing, visibility or reduced motion failed"
    );
    println!(
        "Menu groups, keyboard navigation, panel ownership, resizing, motion, source selection and filtering verified"
    );
    Ok(())
}
fn check_chat(dir: &Path, shots: &Value) -> Result<()> {
    for (name, expected) in [
        ("chat-draft", &["Add a lower third to v2", "Send"][..]),
        ("chat-multiline", &["Add a lower third\nto v2", "Send"][..]),
        (
            "chat-approval",
            &[
                "Review change",
                "Decline",
                "Allow once",
                "Save the storyboard",
            ][..],
        ),
        ("chat-refused", &["No edit was made.", "Send"][..]),
        (
            "chat-pending",
            &["Review change", "Stop", "Save the storyboard"][..],
        ),
        (
            "chat-stopped",
            &[
                "Request stopped.",
                "Send",
                "Edit request",
                "Ask about this cut…",
            ][..],
        ),
        (
            "chat-edit-request",
            &["Add a lower third\nto v2", "Send"][..],
        ),
        ("chat-cleared", &["Current task", "Send"][..]),
        (
            "chat-second",
            &["Review change", "Decline", "Allow once"][..],
        ),
        ("chat-edited", &["Added the lower third.", "Send"][..]),
        (
            "chat-undo",
            &["Review change", "Allow once", "Undo an edit"][..],
        ),
        (
            "chat-restored",
            &["Restored the original cut.", "Send", "Clear chat"][..],
        ),
    ] {
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        for text in expected {
            ensure!(
                has_label(&shots[name], &image, text),
                "The chat panel lost {text} at {name}."
            );
        }
    }
    // The same request also appears in the transcript. Require the original
    // composer location so an inert button cannot pass on the transcript alone.
    let draft = shots["chat-multiline"]["labels"]
        .as_array()
        .context("Missing draft labels.")?
        .iter()
        .find(|label| label["text"] == "Add a lower third\nto v2")
        .context("Missing original multiline request.")?;
    ensure!(
        shots["chat-edit-request"]["labels"]
            .as_array()
            .is_some_and(|labels| labels.contains(draft)),
        "The stopped request was not restored to the message box."
    );
    let proposal = shots["chat-approval"]["chat_approval"]
        .as_str()
        .context("Missing approval")?;
    ensure!(
        proposal.contains("V2")
            && proposal.contains("A calmer morning")
            && proposal.contains("0.00–0.50 s"),
        "Approval lost its version, title or timing."
    );
    ensure!(
        shots["chat-stopped"]["chat_stopped"] == true
            && shots["chat-stopped"]["chat_approval"].is_null()
            && shots["chat-stopped"]["task"].is_null()
            && shots["chat-edit-request"]["chat_stopped"] == true
            && shots["chat-edit-request"]["chat_approval"].is_null()
            && shots["chat-edit-request"]["task"].is_null()
            && shots["chat-restored"]["chat_active"] == true
            && shots["chat-cleared"]["chat_active"] == false,
        "Stopping the edit or clearing the conversation failed."
    );
    let before = &shots["versions"]["chat_graphics"];
    let mut edited = before.clone();
    edited.as_array_mut().context("No v2 storyboard")?.push(serde_json::json!({"kind":"lower_third","text":"A calmer morning","at_s":0.0,"duration_s":0.5}));
    for name in [
        "chat-approval",
        "chat-refused",
        "chat-pending",
        "chat-stopped",
        "chat-edit-request",
        "chat-second",
        "chat-restored",
        "chat-cleared",
    ] {
        ensure!(
            &shots[name]["chat_graphics"] == before,
            "Incorrect storyboard state at {name}."
        );
    }
    ensure!(
        shots["chat-edited"]["chat_graphics"] == edited
            && shots["chat-undo"]["chat_graphics"] == edited,
        "The approved graphic was not saved."
    );
    println!(
        "Chat · sent by button and Enter · streamed text · denied, stopped, approved and undone via scoped MCP · cleared the conversation"
    );
    Ok(())
}
fn check_boards(dir: &Path, shots: &Value) -> Result<()> {
    for (name, expected) in [
        ("brief", &["−", "+", "5"][..]),
        ("four-cuts", &["4"][..]),
        (
            "versions",
            &["V1  /  Beat order", "V5", "Caption", "Title", "Later"][..],
        ),
        (
            "last-version",
            &["V5  /  Beat order", "Follow the reference rhythm", "Later"][..],
        ),
        (
            "compact-versions",
            &[
                "V1",
                "V5  /  Beat order",
                "Follow the reference rhythm",
                "Approve and preview",
            ][..],
        ),
        ("reordered-board", &["Unsaved changes", "Reset version"][..]),
        (
            "board-guard",
            &["Keep your changes?", "Discard draft", "Review changes"][..],
        ),
        (
            "board-returned",
            &["V1  /  Beat order", "Unsaved changes", "Reset version"][..],
        ),
        ("board-reset", &["V1  /  Beat order", "Hook"][..]),
    ] {
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        for label in expected {
            ensure!(
                has_label(&shots[name], &image, label),
                "Missing {label} in {name}"
            );
        }
    }
    ensure!(
        shots["four-cuts"]["requested"] == 4
            && shots["versions"]["requested"] == 5
            && shots["last-version"]["selection"] == 4
            && shots["compact-versions"]["selection"] == 4
            && shots["reordered-board"]["first_role"] != shots["versions"]["first_role"]
            && shots["board-returned"]["dirty_board"] == true
            && shots["board-returned"]["first_role"] == shots["reordered-board"]["first_role"]
            && shots["board-reset"]["dirty_board"] == false
            && shots["board-reset"]["first_role"] == shots["versions"]["first_role"],
        "Storyboard selection, reordering, protection or reset failed"
    );
    println!(
        "Storyboards · version count, compact and wide selection, reorder and draft protection verified"
    );
    Ok(())
}
fn check_exports(dir: &Path, shots: &Value) -> Result<()> {
    for (name, resolution, title) in [
        ("viewer-wide", "1920 × 1080", "Lead with the payoff"),
        ("viewer-chapter", "1920 × 1080", "Lead with the payoff"),
        ("viewer-playing", "1920 × 1080", "Lead with the payoff"),
        ("viewer-scrub", "1920 × 1080", "Lead with the payoff"),
        ("viewer-tall", "1080 × 1920", "Lead with the payoff"),
        ("viewer-second", "1080 × 1920", "Tell the story"),
        ("viewer-square", "1080 × 1080", "Tell the story"),
        ("viewer-post", "1920 × 1080", "Lead with the payoff"),
    ] {
        let shot = &shots[name];
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        let viewer = &shot["viewer"];
        let playing = name == "viewer-playing";
        if name == "viewer-chapter" {
            ensure!(
                has_label(shot, &image, "00:02.50  /  00:15.00")
                    && has_label(shot, &image, "00:02.50    Where did your morning go?"),
                "The player and its active chapter disagree about the exact time."
            );
        }
        for label in [
            "Finished cuts",
            title,
            "Cut 5",
            "Portrait",
            "Landscape",
            "Square",
            resolution,
            "Publishing copy",
            "Daylight — First look",
            "Chapters",
            "Show folder",
            "Copy post",
            "Done",
            if playing { "Pause" } else { "Play" },
        ] {
            ensure!(has_label(shot, &image, label), "Missing {label} in {name}");
        }
        let scale = shot["scale"].as_f64().context("No viewer pixel scale")?;
        let [x, y, r, b]: [u32; 4] = std::array::from_fn(|i| {
            (viewer["screen"][i].as_f64().unwrap_or_default() * scale).round() as u32
        });
        ensure!(
            r > x + 420
                && b > y + 240
                && r < image.width()
                && b < image.height()
                && contrast(
                    &image,
                    [x + (r - x) * 2 / 5, y + 10, r - (r - x) * 2 / 5, b - 10]
                ) > 200,
            "The movie area is blank or clipped in {name}"
        );
        ensure!(
            shot["editor_processes"] == 0 && viewer["playing"] == playing,
            "The viewer opened another editor or played unexpectedly in {name}"
        );
    }
    let time = |key: &str| shots[key]["viewer"]["time"].as_f64().unwrap_or_default();
    ensure!(
        time("viewer-chapter") == 2.5
            && shots["viewer-playing"]["viewer"]["muted"] == true
            && time("viewer-playing") >= 1.25
            && (time("viewer-scrub") - 7.5).abs() < 0.15
            && time("viewer-tall") == time("viewer-scrub")
            && time("viewer-second") < 1.
            && shots["voice"]["viewer"].is_null(),
        "Master playback, seeking, format switching or release failed"
    );
    println!(
        "In-app masters · local playback, three formats, two cuts, posting copy and release verified"
    );
    Ok(())
}
#[test]
fn hidden_text_and_empty_pixels_fail() {
    let mut image = RgbImage::new(24, 16);
    let shot = serde_json::json!({"scale":2.,"labels":[{"text":"Studio","rect":[2,2,4,4]}]});
    assert!(!has_label(&shot, &image, "Studio"));
    image.put_pixel(2, 2, image::Rgb([255; 3]));
    assert!(!has_label(&shot, &image, "Studio"));
    image.put_pixel(5, 5, image::Rgb([255; 3]));
    assert!(has_label(&shot, &image, "Studio"));
    assert!(!has_label(&shot, &image, "Video"));
}

/// Inspect GPU pixels in addition to the layout record. A painted label elsewhere
/// in a dialog or the context row cannot stand in for a missing toolbar button.
fn check_toolbar(shot: &Value, image: &RgbImage) -> Result<[u8; 3]> {
    let scale = shot["scale"].as_f64().context("No screen scale")?;
    let rect = |v: &Value| -> [u32; 4] {
        std::array::from_fn(|i| (v[i].as_f64().unwrap_or_default() * scale).round() as u32)
    };
    let rail = &shot["toolbar"];
    let [left, top, right, bottom] = rect(&rail["rect"]);
    ensure!(
        left > 0
            && right < image.width()
            && top > 0
            && bottom < image.height() / 6
            && bottom - top > 30,
        "Toolbar outside the window"
    );
    let tools = rail["tools"].as_array().context("No toolbar")?;
    let names = [
        "Studio",
        "Video",
        "Motion",
        "Photo",
        "Sound",
        "Vector",
        "Animation",
    ];
    ensure!(tools.len() == names.len(), "Expected all seven tools");
    let light = shot["light"].as_bool().context("Missing mode")?;
    let selected: ui_kit::Accent = serde_json::from_value(shot["accent"].clone())?;
    let palette = ui_kit::Palette::new(light);
    let expected = selected.color(light).to_array();
    let mut previous = left;
    let mut accent = None;
    for (i, (tool, name)) in tools.iter().zip(names).enumerate() {
        let [x, y, r, b] = rect(&tool["rect"]);
        ensure!(
            tool["index"] == i && x >= previous && r < right && top < y && b < bottom && x < r,
            "Overlapping or misplaced {name} segment"
        );
        let label = shot["labels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| {
                let [l, t, s, e] = rect(&v["rect"]);
                v["text"] == name && l > x && s < r && t > y && e < b
            })
            .with_context(|| format!("Missing {name} label inside the toolbar"))?;
        let text = rect(&label["rect"]);
        ensure!(
            contrast(image, text) > 90 && contrast(image, [x + 3, y + 5, text[0] - 3, b - 5]) > 110,
            "Missing glyph or low contrast text for {name}"
        );
        let sample = image.get_pixel((x + r) / 2, y + (3. * scale) as u32).0;
        let low = image.get_pixel((x + r) / 2, b - (3. * scale) as u32).0;
        if shot["tab"] == i {
            ensure!(
                sample == expected[..3] && low == sample,
                "Incorrect solid highlight for {name}: {sample:?}, {low:?} expected {expected:?}"
            );
            accent = Some(sample);
        } else {
            ensure!(
                sample == low
                    && sample != expected[..3]
                    && [palette.well, palette.hover, palette.pressed]
                        .iter()
                        .any(|color| sample == color.to_array()[..3]),
                "Inactive {name} segment must stay neutral: {sample:?}, {low:?}"
            );
        }
        previous = r;
    }
    let plus = rect(&rail["plus"]);
    ensure!(
        previous < plus[0]
            && plus[2] < right
            && top < plus[1]
            && plus[3] < bottom
            && contrast(image, plus) > 100,
        "The module store must be visible inside the toolbar"
    );
    accent.context("No active tool")
}
fn check_appearance(dir: &Path, shots: &Value) -> Result<()> {
    let dialog = image::open(dir.join("appearance.png"))?.to_rgb8();
    let small = image::open(dir.join("compact-appearance.png"))?.to_rgb8();
    for label in [
        "Appearance",
        "Agent panel",
        "Color mode",
        "Accent",
        "Reduce motion",
        "Left",
        "Right",
        "Reset layout",
        "Show",
        "Hide",
        "Dark",
        "Light",
        "Blue",
        "Teal",
        "Violet",
        "Amber",
        "Rose",
        "Speech for new projects",
        "English",
        "Auto-detect",
        "Hindi",
        "Subtitles only",
        "Done",
    ] {
        ensure!(
            has_label(&shots["appearance"], &dialog, label),
            "Missing {label} in Appearance"
        );
        ensure!(
            has_label(&shots["compact-appearance"], &small, label),
            "Missing {label} in the compact Appearance dialog"
        );
    }
    for (name, mode) in [
        ("compact-hindi", "hindi"),
        ("compact-detect", "multilingual"),
    ] {
        let screen = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        ensure!(
            shots[name]["speech"] == mode,
            "Speech selection did not change"
        );
        for label in [
            "Transcription",
            "Speech for new projects",
            "Subtitles only",
            "Done",
        ] {
            ensure!(
                has_label(&shots[name], &screen, label),
                "Missing {label} in {name}"
            );
        }
    }
    let mut colors = HashSet::new();
    for name in [
        "studio",
        "teal",
        "violet",
        "amber",
        "rose",
        "compact",
        "compact-animation",
        "video",
        "motion",
        "photo",
        "sound",
        "vector",
        "animation",
    ] {
        let shot = &shots[name];
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        let color = check_toolbar(shot, &image).with_context(|| format!("Toolbar in {name}"))?;
        let expected = match name {
            "teal" | "violet" | "amber" | "rose" => name,
            _ => "blue",
        };
        ensure!(
            shot["accent"] == expected && shot["light"] == light_review(),
            "Unexpected theme on {name}"
        );
        colors.insert(color);
        if name.starts_with("compact") {
            ensure!(
                (image.width() as f64 / shot["scale"].as_f64().unwrap() - 980.).abs() < 1.
                    && shot["tab"] == if name == "compact" { 0 } else { 6 },
                "Compact toolbar navigation failed"
            );
        }
    }
    ensure!(colors.len() == 5, "Expected five distinct theme accents");
    let light = image::open(dir.join(if light_review() {
        "welcome.png"
    } else {
        "light.png"
    }))?
    .to_rgb8();
    ensure!(
        light
            .get_pixel(light.width() - 4, light.height() / 2)
            .0
            .iter()
            .all(|v| *v > 220),
        "Unpainted area around the agent panel"
    );
    println!(
        "Five distinct accents · icons, labels, solid fill, neutral inactive tools and store verified down to 980 pt"
    );
    Ok(())
}

fn check_workflow(dir: &Path, shots: &Value) -> Result<()> {
    // The global Export action has the same name as the last Studio step.
    // Count only labels inside the five actual hit targets.
    for (name, current, complete, available) in [
        ("studio", 0, 0, 1),
        ("compact", 0, 0, 1),
        ("light", 0, 0, 1),
        ("footage", 0, 1, 2),
        ("via-guide", 1, 1, 2),
        ("brief", 1, 1, 2),
        ("versions", 2, 2, 3),
        ("review", 3, 3, 5),
        ("back-to-versions", 2, 3, 5),
        ("export", 4, 4, 5),
        ("via-export-step", 4, 4, 5),
        ("finished", 4, 5, 5),
    ] {
        let shot = &shots[name];
        let flow = &shot["workflow"];
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        let scale = shot["scale"].as_f64().context("Missing workflow scale")?;
        let px = |p: f64| (p * scale).round() as u32;
        let rect = |v: &Value| -> [u32; 4] {
            std::array::from_fn(|i| px(v[i].as_f64().unwrap_or_default()))
        };
        let [left, top, right, bottom] = rect(&flow["rect"]);
        ensure!(
            shot["step"] == current
                && left > 0
                && right + px(140.) < image.width()
                && top > rect(&shot["toolbar"]["rect"])[3]
                && bottom < image.height()
                && bottom == top + px(36.),
            "Misplaced workflow or incorrect step at {name}"
        );
        let accent = ui_kit::Palette::new((name == "light") != light_review())
            .strong
            .to_array();
        let mut previous = left;
        for (i, title) in ui_kit::STEPS.into_iter().enumerate() {
            let state = if i < complete {
                "Complete"
            } else if i < available {
                "Ready"
            } else {
                "Upcoming"
            };
            let [x, y, r, b] = rect(&flow["steps"][i]);
            ensure!(
                flow["stages"][i] == state
                    && previous < x
                    && r < right
                    && y > top
                    && b < bottom
                    && r > x + px(60.)
                    && b == y + px(32.),
                "Unexpected state or bounds at {name}/{title}"
            );
            let center_y = (y + b) / 2;
            let badge = x + px(20.);
            let active_color = image.get_pixel(badge, center_y - px(7.)).0;
            ensure!(
                (active_color == accent[..3]) == (i == current),
                "Unexpected highlight at {name}/{title}"
            );
            let visible = shot["labels"]
                .as_array()
                .context("Missing text")?
                .iter()
                .any(|entry| {
                    let text @ [l, t, s, e] = rect(&entry["rect"]);
                    entry["text"] == title
                        && l > badge + px(10.)
                        && s < r
                        && t > y
                        && e < b
                        && contrast(&image, text) > 90
                });
            ensure!(
                visible
                    && contrast(
                        &image,
                        [
                            badge - px(8.),
                            center_y - px(8.),
                            badge + px(8.),
                            center_y + px(8.)
                        ]
                    ) > 110,
                "Missing label or badge at {name}/{title}"
            );
            previous = r;
        }
    }
    for (name, step, heading, action) in [
        ("guide-drop", 0, "Start with footage", "Use sample project"),
        ("guide-brief", 0, "Plan your versions", "Go to Brief"),
        (
            "guide-versions",
            2,
            "Approve a storyboard",
            "Go to Versions",
        ),
    ] {
        let shot = &shots[name];
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        ensure!(
            shot["step"] == step
                && has_label(shot, &image, heading)
                && has_label(shot, &image, action),
            "Missing help or bypassed approval in {name}"
        );
    }
    ensure!(
        shots["reused"]["workflow"]["stages"]
            == serde_json::json!(["Complete", "Ready", "Upcoming", "Upcoming", "Upcoming"]),
        "Revising the brief must reset the workflow"
    );
    println!(
        "Studio steps · verified five hit targets, progress, three next-action cards and navigation in both directions"
    );
    Ok(())
}

fn check_review(dir: &Path, shots: &Value) -> Result<()> {
    let ready = shots["review"]["progressive"]
        .as_array()
        .context("No progressive previews")?;
    ensure!(
        ready.len() == 5 && (1..=5).all(|n| ready.contains(&serde_json::json!(format!("v{n}")))),
        "Did not publish all five previews individually"
    );
    let note = &shots["commented"]["notes"][0];
    ensure!(
        note["version"] == "v1"
            && note["text"] == "Faster here"
            && (note["at_s"].as_f64().unwrap_or(0.) - 0.6).abs() < 0.001
            && note["resolved"] == true
            && note["diff"]["changes"]
                .as_array()
                .is_some_and(|items| !items.is_empty()),
        "No timestamped edit or diff"
    );
    for (name, expected) in [
        (
            "history",
            &["Edit history", "Before", "After", "Resolved", "Faster here"][..],
        ),
        (
            "mix",
            &["Mix and match", "Hook", "Middle", "Ending", "Apply mix"][..],
        ),
        ("playing", &["Pause", "Unmute"][..]),
        ("paused", &["Play", "Unmute"][..]),
    ] {
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        for text in expected {
            ensure!(
                has_label(&shots[name], &image, text),
                "Missing {text} in {name}"
            );
        }
    }
    for (name, revisions, resolved) in [
        ("commented", 1, true),
        ("undo", 0, false),
        ("redo", 1, true),
        ("mixed", 2, true),
        ("restored", 0, false),
    ] {
        ensure!(
            shots[name]["edits"] == revisions && shots[name]["notes"][0]["resolved"] == resolved,
            "Unexpected review state at {name}"
        );
    }
    ensure!(
        shots["mixed"]["strategy"] == "custom"
            && shots["restored"]["strategy"] == "hook_first_fast"
            && shots["rated"]["taste"] == serde_json::json!([1, 1, 1]),
        "Failed to mix, restore or capture feedback."
    );
    let frame = |name: &str| -> Result<_> {
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        let scale = shots[name]["scale"].as_f64().unwrap();
        let region = image::imageops::crop_imm(
            &image,
            (90. * scale) as u32,
            (315. * scale) as u32,
            (295. * scale) as u32,
            (165. * scale) as u32,
        );
        Ok(region.to_image())
    };
    let a = frame("review")?;
    let b = frame("commented")?;
    ensure!(
        a != b && frame("undo")? == a && frame("redo")? == b && frame("restored")? == a,
        "Visible review frames did not follow version history."
    );
    ensure!(
        shots["playing"]["playing"] == true
            && shots["playing"]["muted"] == true
            && shots["playing"]["playhead"].as_f64().unwrap_or_default() >= 1.25
            && shots["paused"]["playing"] == false
            && frame("playing")? != a,
        "Playback did not advance."
    );
    println!(
        "Progressive previews · timestamped ACP edit, visible diff, pixel-exact undo and redo, mix, taste and playback verified"
    );
    Ok(())
}

fn check_creative(dir: &Path, shots: &Value) -> Result<()> {
    for (name, expected) in [
        (
            "script",
            &["Write one for me from the footage", "Match to footage"][..],
        ),
        (
            "brand",
            &[
                "Show logo",
                "Title font",
                "Caption font",
                "Colors",
                "Opening",
                "Ending",
                "Import LUT",
                "Save brand kit",
            ][..],
        ),
        (
            "styles",
            &["Main style", "Blend with", "Choose videos", "Match closely"][..],
        ),
        (
            "hooks",
            &[
                "1",
                "5",
                "10",
                "Preview hook",
                "Import my retention CSV",
                "Use this opening",
            ][..],
        ),
        ("hook-preview", &["Pause hook"][..]),
        (
            "finished",
            &[
                "Full export pack",
                "16:9",
                "9:16",
                "1:1",
                "Show publishing copy",
                "Save as template",
                "Save series kit",
            ][..],
        ),
        (
            "save-template",
            &["Name your preset", "Launch rhythm", "Save to library"][..],
        ),
        (
            "library",
            &["Templates", "Launch rhythm", "Series kits", "Launch series"][..],
        ),
    ] {
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        for label in expected {
            ensure!(
                has_label(&shots[name], &image, label),
                "Missing {label} in {name}"
            );
        }
    }
    let draft = image::open(dir.join("inferred.png"))?.to_rgb8();
    let script = fs::read_to_string(root().join("fixtures/launch-demo/script.md"))?;
    let spoken = script
        .lines()
        .enumerate()
        .filter_map(|(i, s)| (i != 3).then_some(s))
        .collect::<Vec<_>>()
        .join("\n");
    ensure!(
        shots["inferred"]["suggested"] == true && has_label(&shots["inferred"], &draft, &spoken),
        "The suggested script must include exactly the five recorded lines."
    );
    ensure!(
        shots["hooks"]["hooks"] == 10
            && shots["hooks"]["hook_preview"] == false
            && shots["hook-preview"]["hook_preview"] == true
            && shots["hook-preview"]["hook_playing"] == true
            && matches!(shots["hook-preview"]["hook_playhead"].as_f64(), Some(t) if (0.5..3.).contains(&t)),
        "The selected hook did not render and play."
    );
    ensure!(
        shots["finished"]["covers"] == 3,
        "Did not load all three covers."
    );
    let library = planner::Collection::load(&dir.join("profile/studio"))?;
    let locked = image::open(dir.join("locked.png"))?.to_rgb8();
    let reused = image::open(dir.join("reused.png"))?.to_rgb8();
    ensure!(
        has_label(
            &shots["locked"],
            &locked,
            "A series kit locks this look. Unlock the series in Brief to change it."
        ) && shots["locked"]["series"] == "Launch series"
            && shots["reused"]["template"] == "Launch rhythm"
            && has_label(&shots["reused"], &reused, "Restore previous brief")
            && ["locked", "reused"]
                .into_iter()
                .all(|name| shots[name]["draft"] == true && shots[name]["can_export"] == false)
            && shots["enabled"]["draft"] == false
            && shots["enabled"]["can_export"] == true,
        "A changed brief must require new storyboards or a return to the approved brief."
    );
    ensure!(
        library.templates.len() == 1
            && library.templates[0].name == "Launch rhythm"
            && library.series.len() == 1
            && library.series[0].name == "Launch series"
            && library.templates[0].brand == library.series[0].brand,
        "Template or series kit did not survive a reload."
    );
    let key = library.series[0]
        .brand
        .logo
        .as_ref()
        .context("No portable brand logo")?;
    ensure!(
        media_brain::hash(&dir.join(format!("profile/studio/logos/{key}.png")))? == *key,
        "The saved logo changed."
    );
    println!("Script, brand, style, 10 openings, hook playback, covers and saved library verified");
    Ok(())
}

fn check_narration(dir: &Path, shots: &Value) -> Result<()> {
    for (name, consent) in [("voice", false), ("consent", true), ("voice-reset", false)] {
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        ensure!(
            has_label(&shots[name], &image, "synthetic-test.wav")
                && has_label(
                    &shots[name],
                    &image,
                    "This is my voice and I consent to using it in this edition"
                )
                && shots[name]["voice_consent"] == consent
                && shots[name]["can_render_voice"] == consent,
            "The selected recording was not gated by its own consent."
        );
    }
    for (name, labels) in [
        (
            "draft",
            &[
                "Draft with agent",
                "Haz tiempo para",
                "concentrarte.",
                "Export edition",
            ][..],
        ),
        ("edition", &["Your edition is ready", "Show edition"][..]),
    ] {
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        for label in labels {
            ensure!(
                has_label(&shots[name], &image, label),
                "Missing {label} in {name}"
            );
        }
    }
    let folder = Path::new(
        shots["edition"]["edition"]
            .as_str()
            .context("No edition was created.")?,
    )
    .canonicalize()?;
    let project = project::Project::open(dir.join("projects/launch-demo.cutroom"))?;
    ensure!(
        folder.starts_with(project.root.join("renders/final/editions/v1")),
        "Unexpected narration destination."
    );
    verify::check_edition(&project, &folder, &dir.join("synthetic-test.wav"))?;
    println!(
        "Consent, reset, Spanish draft, timed captions, alternate voice and three editable editions verified"
    );
    Ok(())
}

/// Use an approved, throwaway cut to exercise every in-shell editor without
/// ever starting a desktop module. Verify independently saved files too.
pub fn workspace_check() -> Result<()> {
    use craft_adapter::{App, Intent, Session};
    use render_farm::{Queue, artwork::Design};
    build_shell()?;
    let dir = fresh("workspace-check")?;
    println!("Checking in-window tools in {}", dir.display());
    let queue = Queue::default();
    let (p, lib) = render_farm::import(&root().join("fixtures/launch-demo"), &dir, "mock", &queue)?;
    let brief = planner::Brief {
        versions: 1,
        ..Default::default()
    };
    brief.save(&p)?;
    let plans = planner::plan_versions(&lib, &brief)?;
    planner::agent::write_plan(&p, &lib, &plans[0])?;
    render_farm::previews(&p, &lib, &plans, &queue)?;
    run(
        Command::new(executable("shell"))
            .args(review_args())
            .arg("--on-demand")
            .env("CUTROOM_DATA_DIR", dir.join("profile"))
            .arg("--tools-check")
            .arg(&dir)
            .arg("--pro")
            .arg(&p.root),
        300,
    )?;
    let report: Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
    ensure!(
        report["error"].is_null(),
        "Tool check stopped: {}",
        report["error"]
    );
    let shots = &report["shots"];
    for (name, index, labels) in [
        (
            "cut-selection",
            1,
            &[
                "Choose a version",
                "V1    Lead with the payoff    ·    0:15",
            ][..],
        ),
        (
            "quick-video",
            1,
            &["Full editor", "Video timeline", "Captions", "Later", "Play"][..],
        ),
        ("quick-scrub", 1, &["Video timeline", "Apply changes"][..]),
        (
            "quick-picture",
            1,
            &["Picture source", "Zoom", "Dissolve"][..],
        ),
        (
            "quick-trim",
            1,
            &["Trim to playhead", "Trim start", "Trim end"][..],
        ),
        (
            "quick-motion",
            2,
            &["Motion graphics", "On-screen text", "Lower third"][..],
        ),
        (
            "quick-photo",
            3,
            &["Photo covers", "Choose a cover", "Save cover"][..],
        ),
        ("quick-cover", 3, &["Saved cover", "Pick frame"][..]),
        (
            "quick-sound",
            4,
            &["Sound mix", "Dialogue", "Under speech"][..],
        ),
        (
            "quick-vector",
            5,
            &["Vector artwork", "Add a layer", "Save artwork"][..],
        ),
        (
            "quick-animation",
            6,
            &["Animation scenes", "Save scene", "Timing"][..],
        ),
        (
            "small-tools",
            1,
            &["Full editor", "Video timeline", "Captions"][..],
        ),
        (
            "light-tools",
            2,
            &["Full editor", "Motion graphics", "Apply changes"][..],
        ),
        ("return-review", 0, &["Review cuts", "Open in Video"][..]),
    ] {
        let shot = &shots[name];
        let pixels = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        ensure!(
            shot["tab"] == index && shot["approved"] == true,
            "Unexpected tool in {name}."
        );
        for &title in labels {
            ensure!(
                has_label(shot, &pixels, title),
                "Missing visible {title} in {name}."
            );
        }
        ensure!(
            contrast(
                &pixels,
                [72, 410, pixels.width() / 2, pixels.height() - 300]
            ) > 312,
            "The project preview in {name} is blank."
        );
        if (1..=4).contains(&index) {
            let r = &shot["ruler"];
            let bounds = std::array::from_fn(|i| {
                (r[i].as_f64().unwrap_or_default() * shot["scale"].as_f64().unwrap_or_default())
                    as u32
            });
            ensure!(
                contrast(&pixels, bounds) > 300,
                "No visible timeline in {name}."
            );
        }
    }
    ensure!(
        shots.as_object().is_some_and(|all| all
            .values()
            .all(|shot| shot["editor_processes"] == 0 && shot["full"] == false)),
        "A tool click opened a separate desktop."
    );
    ensure!(
        shots["quick-play"]["playing"] == true
            && (shots["quick-scrub"]["playhead"]
                .as_f64()
                .unwrap_or_default()
                / plans[0].duration()
                - 0.43)
                .abs()
                < 0.01,
        "Playback or timeline scrubbing failed."
    );
    ensure!(
        shots["quick-reorder"]["changed"] == true
            && shots["quick-applied"]["edits"] == 1
            && shots["quick-applied"]["first_role"] != shots["quick-video"]["first_role"]
            && shots["quick-undone"]["edits"] == 0
            && shots["quick-undone"]["first_role"] == shots["quick-video"]["first_role"],
        "Reordering or undo did not restore the original scene."
    );
    ensure!(
        shots["quick-returned"]["changed"] == true
            && shots["quick-returned"]["edits"] == 0
            && shots["quick-shorter"]["edits"] == 1
            && (shots["quick-shorter"]["seconds"]
                .as_f64()
                .context("Missing cut duration")?
                - (plans[0].duration() - 14. / 24.))
                .abs()
                < 1e-6
            && shots["quick-untrimmed"]["seconds"] == shots["quick-video"]["seconds"]
            && shots["quick-untrimmed"]["edits"] == 0,
        "The editor lost a draft, changed the trim point or failed to undo."
    );
    for name in ["edit-guard", "graphic-guard"] {
        let pixels = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        ensure!(
            shots[name]["pending"] == true
                && ["Keep your changes?", "Review changes", "Discard draft"]
                    .iter()
                    .all(|label| has_label(&shots[name], &pixels, label)),
            "A pending draft was ignored in {name}."
        );
    }
    ensure!(
        shots["quick-note"]["edits"] == 1
            && shots["quick-note"]["notes"][0]["resolved"] == true
            && shots["quick-note-undone"]["edits"] == 0,
        "The note at the playhead did not reach Review history."
    );
    ensure!(
        shots["quick-title"]["edits"] == 1
            && shots["quick-mixed"]["edits"] == 2
            && shots["quick-mixed"]["duck"] != shots["quick-sound"]["duck"],
        "Motion or mix edits were lost."
    );
    let edited = planner::agent::read_plan(&p.root, "v1")?;
    ensure!(
        edited.beats[0].motion_graphics[0].kind == planner::GraphicKind::LowerThird,
        "The saved graphic did not move."
    );
    ensure!(
        planner::review::revise(&p, &lib, &plans[0], &edited, "Stale draft").is_err(),
        "A stale quick edit overwrote newer decisions."
    );
    let cover = render_farm::CoverChoice::load(&p, 0).context("Missing cover choice")?;
    ensure!(
        cover.plan == edited && (cover.at / edited.duration() - 0.31).abs() < 0.01,
        "Cover choice did not follow the scrubber."
    );
    let other = render_farm::CoverChoice::load(&p, 1).context("Missing second cover choice")?;
    ensure!(
        cover.headline.contains("more ")
            && shots["quick-headline"]["pending"] == true
            && shots["quick-revised-cover"]["pending"] == false
            && other.plan == edited
            && (other.at / edited.duration() - 0.62).abs() < 0.01
            && other.headline != cover.headline,
        "A new headline or second frame overwrote the original cover."
    );
    for app in [App::Vector, App::Animation] {
        let (design, path) = Design::latest(&p, app).context("Missing artwork")?;
        let mut session = Session::headless(app, &p.root)?;
        session.execute(Intent::Open(&path))?;
        session.execute(Intent::Inspect)?;
        if app == App::Vector {
            ensure!(
                design.layers.len() == 5 && path.with_extension("svg").is_file(),
                "Missing SVG artwork."
            );
            ensure!(
                image::image_dimensions(path.with_extension("png"))? == (1280, 720),
                "Wrong logo size."
            );
        } else {
            let movie = media_brain::probe(&path.with_extension("mp4"))?;
            ensure!(
                movie.width == 1280 && movie.height == 720 && (movie.duration - 2.).abs() < 0.02,
                "Missing animated scene."
            );
        }
    }
    let low = serde_json::from_slice(&fs::read(p.root.join("renders/previews/index.json"))?)?;
    let report = render_farm::export(&p, &lib, &[edited], low, &queue)?;
    ensure!(
        image::image_dimensions(p.root.join(&report.pack.thumbnails[0]))? == (1280, 720),
        "The selected cover did not reach the pack."
    );
    let mut photo = Session::headless(App::Photo, &p.root)?;
    photo.execute(Intent::Open(&p.root.join("craft/photo/cover-1.psd")))?;
    ensure!(
        !photo.execute(Intent::Inspect)?.is_null(),
        "Cover is not editable."
    );
    let assets: Vec<Value> = serde_json::from_slice(&fs::read(p.root.join("assets.json"))?)?;
    for extension in ["svg", "anicraft", "psd"] {
        ensure!(
            assets.iter().any(
                |a| a["path"].as_str().is_some_and(|n| n.ends_with(extension))
                    && a["license"].is_string()
                    && a["source"].is_string()
            ),
            "Missing rights for {extension}."
        );
    }
    println!(
        "Six native tools · no desktop processes · playback, reorder, undo, titles, mix, cover, SVG and animated scene verified"
    );
    Ok(())
}
