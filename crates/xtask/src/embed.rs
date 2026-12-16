use crate::{root, ui};
use anyhow::{Context, Result, ensure};
use craft_adapter::App;
use planner::Brief;
use render_farm::Queue;
use serde_json::{Value, json};
use std::{fs, process::Command};

pub fn check() -> Result<()> {
    if !App::Video.desktop().is_file()
        && root().join("third_party/filmcraft/.git").exists()
        && std::env::var_os("CUTROOM_MODULE_DIR").is_none()
    {
        ensure!(
            Command::new("just")
                .args(["desktop", "video"])
                .status()?
                .success(),
            "The Video desktop build stopped. Check its source pin and try just desktop video."
        );
    }
    ensure!(
        App::Video.desktop().is_file(),
        "Install the Video editor or run just sources and just desktop video first."
    );
    ui::build_shell()?;
    let dir = ui::fresh("embed-check")?;
    let queue = Queue::default();
    let (project, library) =
        render_farm::import(&root().join("fixtures/launch-demo"), &dir, "mock", &queue)?;
    let brief = Brief {
        versions: 1,
        ..Default::default()
    };
    project::save_json(&project.root.join("brief.json"), &brief)?;
    let plans = planner::plan_versions(&library, &brief)?;
    planner::agent::write_plan(&project, &library, &plans[0])?;
    live_preview(
        &dir,
        &project,
        (plans[0].duration() * plans[0].target.fps).round() as u64,
    )?;
    // Start from a fresh unrendered storyboard to cover the Live switch
    // and explicit approval in the desktop, too.
    let (project, library) =
        render_farm::import(&root().join("fixtures/launch-demo"), &dir, "mock", &queue)?;
    project::save_json(&project.root.join("brief.json"), &brief)?;
    let plans = planner::plan_versions(&library, &brief)?;
    planner::agent::write_plan(&project, &library, &plans[0])?;
    println!("Checking a new local Video edit in {}", dir.display());
    ui::run(
        Command::new(ui::executable("shell"))
            .args(ui::review_args())
            .env("CUTROOM_DATA_DIR", dir.join("profile"))
            .env_remove("CUTROOM_IDLE_MINUTES")
            .arg("--pro")
            .arg("--on-demand")
            .arg("--embed-check")
            .arg(&dir)
            .arg(&project.root),
        240,
    )?;
    let data: Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
    ensure!(
        data["error"].is_null(),
        "Embedding stopped: {}",
        data["error"]
    );
    ensure!(
        project
            .history()?
            .iter()
            .any(|entry| entry["action"] == "live_preview"
                && entry["detail"]["frames"]
                    == (plans[0].duration() * plans[0].target.fps).round() as u64),
        "Live mode did not build the selected storyboard in Video."
    );
    ensure!(data["minimized"] == true, "No minimize acknowledgment.");
    let records = data["embedding"]
        .as_array()
        .context("Missing geometry checks.")?;
    let expected = [
        "Open",
        "Moved",
        "Resized",
        "Hidden",
        "Restored",
        "Recovered",
        "CancelSave",
    ];
    ensure!(records.len() == expected.len(), "Missing editor checks.");
    for (record, name) in records.iter().zip(expected) {
        let pane = &record["pane"];
        let window = &record["window"];
        #[cfg(target_os = "macos")]
        ensure!(
            window["accessory"] == true,
            "The hosted editor appeared as a separate Dock app at {name}."
        );
        ensure!(
            record["check"] == name
                && window["decorated"] == false
                && window["visible"] == (name != "Hidden")
                && window["visible"] == pane["visible"],
            "Unexpected window at {name}."
        );
        if let Some(path) = record["capture"].as_str() {
            let image = image::open(dir.join(path))?.to_rgb8();
            let (w, h) = image.dimensions();
            ensure!(
                json!([w, h]) == window["size"]
                    && w > 800
                    && h > 450
                    && ui::contrast(&image, [0, 0, w, h]) > 220
                    && ui::contrast(&image, [0, h / 2, w, h]) > 150,
                "Blank or mis-sized Video pane at {name}."
            );
            ensure!(
                record["widget"]
                    .as_str()
                    .is_some_and(|s| s.contains("Razor")),
                "Missing editor tool."
            );
        }
        println!(
            "{name}: pid {}, position {}, size {}, visible {}",
            record["pid"], window["position"], window["size"], window["visible"]
        );
    }
    for (name, labels) in [
        (
            "approved-plan",
            &["Approve and preview", "Versions", "Live"][..],
        ),
        (
            "host",
            &["Video", "Timeline", "Agent", "Video playhead"][..],
        ),
        (
            "live-approval",
            &[
                "Review change",
                "Trim the clip",
                "Allow once",
                "Video playhead",
            ][..],
        ),
        (
            "live-edited",
            &["The timeline is ready for review.", "Video playhead"][..],
        ),
        ("resized", &["Video", "Timeline"][..]),
        ("unminimized", &["Video", "Timeline"][..]),
        ("studio-return", &["Your footage", "Continue to brief"][..]),
        ("restart", &["Video stopped responding", "Restart"][..]),
        (
            "recovered",
            &["Video", "Timeline", "Render saved preview"][..],
        ),
        ("documents", &["Choose a timeline", "Keep editing"][..]),
        ("transcript", &["morning", "intro.mp4", "intro-alt.mp4"][..]),
        (
            "quick-return",
            &["Video timeline", "Full editor", "Revert"][..],
        ),
        (
            "switch-guard",
            &[
                "Unsaved changes",
                "Review in Video",
                "Save or discard…",
                "Stay here",
                "Video has unsaved changes. Save your work before switching projects.",
            ][..],
        ),
        (
            "quit-guard",
            &[
                "Unsaved changes",
                "Review in Video",
                "Save or discard…",
                "Stay here",
                "Video has unsaved changes. Save your work before quitting.",
            ][..],
        ),
        (
            "close-session",
            &["Revert timeline?", "Keep changes", "Discard changes"][..],
        ),
        (
            "running-session",
            &[
                "Performance",
                "1 running",
                "Show document",
                "Unsaved changes",
            ][..],
        ),
        ("unsaved-retained", &["Video timeline", "Revert"][..]),
        (
            "saved-session",
            &["Quick tools", "Render saved preview"][..],
        ),
        ("quick-after-idle", &["Full editor", "Video timeline"][..]),
        (
            "released",
            &["Full editor", "Video timeline", "Edit this moment"][..],
        ),
    ] {
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        for label in labels {
            ensure!(
                ui::has_label(&data["shots"][name], &image, label),
                "Missing {label} in {name}"
            );
        }
    }
    ensure!(
        data["shots"]["quick-return"]["editor_processes"] == 1
            && data["shots"]["quick-return"]["full"] == false
            && data["shots"]["switch-guard"]["editor_processes"] == 1
            && data["shots"]["quit-guard"]["editor_processes"] == 1
            && data["project"] == project.root.to_string_lossy().as_ref()
            && data["shots"]["released"]["editor_processes"] == 0,
        "The full editor did not close after explicit confirmation."
    );
    let opened = &records[0];
    let shots = &data["shots"];
    ensure!(
        shots["running-session"]["sessions"] == "soon"
            && shots["unsaved-retained"]["editor_processes"] == 1
            && shots["saved-session"]["editor_processes"] == 1
            && shots["saved-session"]["full"] == true
            && shots["quick-after-idle"]["editor_processes"] == 0
            && shots["quick-after-idle"]["full"] == false,
        "Automatic closing failed to protect unsaved work or relaunched a saved editor."
    );
    println!(
        "Idle sessions · protected the recovered edit, closed a saved editor and returned to quick tools without relaunching"
    );
    let edited = &records[2];
    let approval = shots["live-approval"]["chat_approval"]
        .as_str()
        .context("Video did not request approval.")?;
    ensure!(
        approval.starts_with("Trim clip ")
            && approval.contains("moving its end 1 frame earlier")
            && approval.contains("v1-preview.fcproj")
            && opened["playhead"] == 1.5
            && opened["dirty"] == false
            && edited["dirty"] == true
            && edited["opening_frames"]
                .as_u64()
                .is_some_and(|n| Some(n + 1) == opened["opening_frames"].as_u64())
            && opened["saved_timeline_hash"].is_string()
            && edited["saved_timeline_hash"] == opened["saved_timeline_hash"]
            && shots["live-edited"]["full"] == true
            && shots["live-edited"]["editor_processes"] == 1
            && project
                .history()?
                .iter()
                .filter(|entry| entry["action"] == "video.trim"
                    && entry["detail"]["live"] == true
                    && entry["detail"]["approved"] == true)
                .count()
                == 1,
        "The live composer lost its timeline, approval, unsaved edit or preserved source."
    );
    println!(
        "Native chat · current Video playhead and selection · approved one-frame trim · saved file unchanged"
    );
    let warm = &records[4];
    let recovered = &records[5];
    ensure!(
        opened["bridge"] == true
            && opened["clicked"] == "Razor"
            && opened["key"] == "Selection"
            && warm["tool"] == "Razor"
            && opened["pid"] == warm["pid"]
            && warm["pid"] != recovered["pid"],
        "Input or process checks failed."
    );
    ensure!(
        records[1]["window"]["position"] != opened["window"]["position"]
            && records[2]["window"]["size"] != opened["window"]["size"],
        "No resize or move."
    );
    ensure!(
        warm["journal"].is_number()
            && warm["live_mcp"] == true
            && recovered["recovered"] == true
            && recovered["idle_protected"] == true
            && recovered["sequence"] == warm["sequence"]
            && records[6]["pid"] == recovered["pid"]
            && records[6]["cancelled_save"] == true
            && dir.join("video-save-prompt.png").is_file(),
        "Unsaved changes were lost."
    );
    println!(
        "Shared GPU pane passed · real control and bridge · warm tab {:.1} ms · unsaved sequence recovered after kill",
        warm["warm_ms"].as_f64().context("No timing.")?
    );
    Ok(())
}

/// The scripted agent builds this approved preview in a blank, private
/// editor through the real render MCP service and the authenticated bridge.
fn live_preview(dir: &std::path::Path, p: &project::Project, frames: u64) -> Result<()> {
    use acp_client::{Agent, Manager};
    use craft_host::{Editor, Launch, Pane, Phase};
    use mcp_hub::{Action, SessionRequest};
    use std::time::{Duration, Instant};
    let pane = Pane {
        position: [400, 450],
        size: [1890, 1200],
        visible: true,
        front: true,
    };
    let profile = tempfile::tempdir()?;
    let mut editor = Editor::start(
        Launch {
            app: App::Video,
            binary: App::Video.desktop(),
            root: p.root.clone(),
            profile: profile.path().into(),
            document: None,
            sequence: None,
            recovery: false,
            checking: false,
            seek: None,
        },
        pane,
        || {},
    );
    let result = (|| -> Result<()> {
        let start = Instant::now();
        let ep = loop {
            let state = editor.status();
            ensure!(
                matches!(state.phase, Phase::Starting | Phase::Ready)
                    && start.elapsed() < Duration::from_secs(50),
                "Live Video could not open."
            );
            if state.window.is_some_and(|w| pane.matches(&w))
                && let Some(ep) = state.endpoint
            {
                break ep;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut ui = ep.session(Duration::from_secs(10))?;
        let before = ui.execute(craft_adapter::Intent::Inspect)?;
        println!(
            "Live before preview: dirty {}, sequence {}",
            before["dirty"], before["activeSequence"]
        );
        let mut queue = Queue::new(|e| println!("{} {}", e.id, e.stage));
        queue.watch("v1", ep.clone())?;
        let manager = Manager::default();
        let agent = Agent::new(
            "mock",
            "Scripted agent",
            ui::executable("mock-agent"),
            vec![],
        );
        let result = mcp_hub::run_with_editors(
            &manager,
            SessionRequest {
                project: p,
                agent: &agent,
                binary: &ui::executable("cutroom-mcp"),
                action: Action::Preview,
            },
            std::slice::from_ref(&ep),
            Some(queue),
            |_| false,
        )?;
        let sequence = ui.execute(craft_adapter::Intent::Timeline)?;
        ensure!(
            sequence["durationFrames"] == frames
                && p.history()?
                    .iter()
                    .any(|entry| entry["action"] == "live_preview"
                        && entry["detail"]["frames"] == frames),
            "The approved preview was not built in the editor."
        );
        ui.execute(craft_adapter::Intent::Screenshot(
            &dir.join("live-preview.png"),
        ))?;
        println!(
            "{} agent tools, {frames} frames assembled in the live editor",
            result.calls
        );
        let document = p.root.join("craft/film/v1-preview.fcproj");
        let original = media_brain::hash(&document)?;
        let requested = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let approvals = requested.clone();
        ui.execute(craft_adapter::Intent::Seek(1.5))?;
        ensure!(
            ui.execute(craft_adapter::Intent::Timeline)?["playhead_s"] == 1.5,
            "The active Video playhead was not read in seconds."
        );
        let chat = mcp_hub::run_chat(
            &manager,
            mcp_hub::Chat {
                project: p,
                draft_brief: None,
                agent: &agent,
                binary: &ui::executable("cutroom-mcp"),
                message: "Trim the opening picture in Video",
                previous: &[],
                workspace: "Video",
                selected: Some("v1"),
                playhead_s: 0.,
                unavailable: &[],
                editors: &[mcp_hub::LinkedEditor {
                    active: true,
                    endpoint: ep,
                    document: document.clone(),
                }],
                activity: Some(std::sync::Arc::new(|name, status| {
                    println!("Chat · {name} {status:?}")
                })),
            },
            std::sync::Arc::new(move |action| {
                approvals.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                action.starts_with("Trim clip ")
                    && action.contains("moving its end 1 frame earlier")
                    && action.contains("v1-preview.fcproj")
            }),
            |_| false,
        )?;
        let after = ui.execute(craft_adapter::Intent::Timeline)?;
        let first = |s: &Value| s["video"][0]["items"][0]["durationFrames"].as_u64();
        ensure!(
            requested.load(std::sync::atomic::Ordering::Relaxed) == 1
                && chat.calls >= 4
                && first(&after).is_some_and(|n| Some(n + 1) == first(&sequence))
                && ui.execute(craft_adapter::Intent::Inspect)?["dirty"] == true
                && media_brain::hash(&document)? == original
                && p.history()?.iter().any(|h| h["action"] == "video.trim"
                    && h["detail"]["live"] == true
                    && h["detail"]["approved"] == true),
            "The approved chat edit did not reach the active timeline or saved it without asking."
        );
        println!(
            "Chat trimmed one frame in the live timeline after one approval. The saved document is unchanged."
        );
        Ok(())
    })();
    editor.shutdown();
    result
}
