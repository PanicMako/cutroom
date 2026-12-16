//! Launch a private texture, close-handler and adapter test.
use anyhow::{Result, ensure};
use craft_adapter::{APPS, App, Intent, Session};
use craft_host::{Editor, Launch, Pane, Phase};
use std::{
    thread::sleep,
    time::{Duration, Instant},
};
fn main() -> Result<()> {
    let app = APPS[std::env::args()
        .nth(1)
        .unwrap_or("0".into())
        .parse::<usize>()?];
    let root = std::env::current_dir()?
        .join("out/dock-probes")
        .join(app.slug());
    std::fs::create_dir_all(&root)?;
    let profile = tempfile::tempdir()?;
    let example = tempfile::tempdir_in(&root)?;
    let mut document = None;
    if app != App::Video {
        let ext = match app {
            App::Motion => "ecproj",
            App::Photo => "psd",
            App::Sound => "scraft",
            _ => app.slug(),
        };
        let path = example.path().join(format!("Docking.{ext}"));
        let mut session = Session::headless(app, &root)?;
        session.execute(Intent::New("Docking"))?;
        session.execute(Intent::Save(&path))?;
        ensure!(path.exists(), "The sample document was not created.");
        document = Some(path);
    }
    let pane = Pane {
        position: [300, 400],
        size: [1970, 1290],
        visible: true,
        front: true,
    };
    let gpu = craft_host::Gpu::offscreen()?;
    let mut editor = Editor::start_in_window(
        Launch {
            app,
            binary: app.desktop(),
            root: root.clone(),
            profile: profile.path().into(),
            document,
            sequence: None,
            recovery: false,
            checking: true,
            seek: None,
        },
        pane,
        Default::default(),
        Some(gpu.clone()),
        || {},
    );
    let start = Instant::now();
    let result = (|| -> Result<()> {
        loop {
            let s = editor.status();
            println!("{:?} {:?} {:?}", s.phase, s.pid, s.window);
            ensure!(
                matches!(s.phase, Phase::Ready | Phase::Starting)
                    && start.elapsed() < Duration::from_secs(45),
                "Editor unavailable"
            );
            if let Some(ep) = s.endpoint {
                sleep(Duration::from_millis(400));
                let mut session = ep.session(Duration::from_secs(10))?;
                let mut state = session.execute(Intent::UiInspect)?;
                if app == App::Photo && state["dialogs"].as_array().is_some_and(|d| !d.is_empty()) {
                    // This probe owns a temporary profile and a generated document.
                    // Never make a graphics preference choice in a user's editor.
                    session.execute(Intent::KeepSoftwareGraphics(&state))?;
                    state = session.execute(Intent::UiInspect)?;
                    ensure!(
                        state["dialogs"].as_array().is_some_and(Vec::is_empty),
                        "Photo's software graphics notice did not close."
                    );
                    println!("Using software graphics in the temporary Photo profile");
                }
                println!(
                    "state keys {:?}",
                    state.as_object().unwrap().keys().collect::<Vec<_>>()
                );
                let mut bridge = Session::bridge(&ep, &root)?;
                let document = bridge.execute(Intent::Inspect)?;
                ensure!(!document.is_null(), "The desktop did not return a project.");
                println!(
                    "Live project through the MCP bridge, {} bytes",
                    document.to_string().len()
                );
                if app == App::Video {
                    let widgets = session.execute(Intent::Elements("tools."))?;
                    println!(
                        "widgets {}",
                        widgets.to_string().chars().take(800).collect::<String>()
                    );
                    println!(
                        "before {}, window {}, dialog {}",
                        state["ui"]["tool"], state["window"], state["dialog"]
                    );
                    session.execute(Intent::Click("tools.Razor"))?;
                    sleep(Duration::from_millis(240));
                    println!(
                        "click {}",
                        session.execute(Intent::UiInspect)?["ui"]["tool"]
                    );
                    session.execute(Intent::Key("V"))?;
                    sleep(Duration::from_millis(240));
                    println!("key {}", session.execute(Intent::UiInspect)?["ui"]["tool"]);
                }
                if app != App::Animation {
                    let capture = root.join(format!("capture-{}.png", std::process::id()));
                    session.execute(Intent::Screenshot(&capture))?;
                    ensure!(capture.is_file(), "Missing readback");
                }
                let moved = Pane {
                    size: [1620, 1040],
                    position: [480, 450],
                    ..pane
                };
                for target in [pane, moved, moved.hidden(), pane] {
                    editor.place(target);
                    let step = Instant::now();
                    loop {
                        let current = editor.status();
                        ensure!(
                            current.pid == s.pid && current.phase == Phase::Ready,
                            "Editor exited."
                        );
                        if let Some(window) = current.window
                            && target.matches(&window)
                        {
                            println!("Matched {window:?}");
                            break;
                        }
                        ensure!(
                            step.elapsed() < Duration::from_secs(6),
                            "Dock mismatch at {target:?}: {:?}",
                            current.window
                        );
                        sleep(Duration::from_millis(20));
                    }
                }
                let (texture, _, _) = editor
                    .frame()
                    .ok_or_else(|| anyhow::anyhow!("Missing texture."))?;
                ensure!(
                    [texture.width(), texture.height()] == pane.size,
                    "Wrong texture dimensions."
                );
                let pixels = craft_host::readback(&gpu, &texture)?;
                ensure!(
                    pixels.as_chunks::<4>().0.iter().any(|p| p != &pixels[..4]),
                    "Blank imported editor texture."
                );
                let state = session.execute(Intent::UiInspect)?;
                let saved = session.saved(&state);
                let allowed = editor.ask_close().recv_timeout(Duration::from_secs(10))?;
                println!(
                    "Imported {} × {} pixels · saved {saved:?} · close allowed {allowed}",
                    texture.width(),
                    texture.height()
                );
                if matches!(app, App::Photo | App::Animation) || saved == Some(true) {
                    ensure!(allowed, "The freshly saved document refused to close.");
                }
                break;
            }
            sleep(Duration::from_millis(400));
        }
        Ok(())
    })();
    editor.shutdown();
    result
}
