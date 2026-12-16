//! External contracts run against the actual pinned release executables.
//! There is intentionally no mock, feature gate or missing-binary skip here.
use anyhow::{Context, Result, ensure};
use craft_adapter::{
    APPS, App, Delivery,
    Intent::{self, *},
    Placement, Session, Transform as Motion, inspect_sequence,
};
use serde_json::Value;
use std::{fs, path::Path, process::Command};
use tempfile::{TempDir, tempdir};

fn ffmpeg(output: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-nostdin"])
        .args(args)
        .args(["-threads", "1"])
        .arg(output)
        .status()?;
    ensure!(status.success(), "Cannot create input for adapter contract");
    Ok(())
}
fn workspace() -> Result<TempDir> {
    let dir = tempdir()?;
    ffmpeg(
        &dir.path().join("clip.mp4"),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=24:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=f=420:d=2:r=48000",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
        ],
    )?;
    ffmpeg(
        &dir.path().join("music.wav"),
        &["-f", "lavfi", "-i", "sine=f=228:d=2:r=48000"],
    )?;
    ffmpeg(
        &dir.path().join("still.png"),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180",
            "-frames:v",
            "1",
        ],
    )?;
    fs::write(
        dir.path().join("line.srt"),
        "1\n00:00:00,250 --> 00:00:01,000\nA new day\n\n",
    )?;
    fs::write(
        dir.path().join("neutral.cube"),
        "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
    )?;
    Ok(dir)
}
fn run(s: &mut Session, op: Intent<'_>) -> Result<Value> {
    let v = s.execute(op)?;
    eprintln!(
        "{op:?} => {}",
        v.to_string().chars().take(210).collect::<String>()
    );
    Ok(v)
}
fn number(v: &Value) -> Result<u64> {
    v.as_u64()
        .with_context(|| format!("Expected numeric id, received {v}"))
}
fn probe(path: &Path, stream: &str) -> Result<Value> {
    let output = Command::new("ffprobe")
        .args([
            "-loglevel",
            "error",
            "-show_streams",
            "-of",
            "json",
            "-select_streams",
            stream,
        ])
        .arg(path)
        .output()?;
    ensure!(output.status.success(), "File was not playable");
    let json: Value = serde_json::from_slice(&output.stdout)?;
    ensure!(json["streams"][0].is_object(), "Missing {stream}");
    Ok(json["streams"][0].clone())
}
#[test]
fn catalogs_and_capabilities() -> Result<()> {
    for app in APPS {
        app.check_catalog()?;
        let intents = app.intents(false);
        assert!(
            intents.contains(&"project.new")
                && intents.contains(&"project.open")
                && intents.contains(&"project.save")
        );
        assert!(!intents.contains(&"ui.screenshot"));
        assert_eq!(
            app.intents(true).contains(&"ui.screenshot"),
            app != App::Animation
        );
    }
    Ok(())
}
#[test]
fn filmcraft_edit_and_roundtrip() -> Result<()> {
    let dir = workspace()?;
    let r = dir.path().canonicalize()?;
    let mut session = Session::headless(App::Video, &r)?;
    let s = &mut session;
    run(s, New("Contract"))?;
    assert_eq!(run(s, Autosave)?["running"], false);
    run(
        s,
        Sequence {
            name: "Main",
            width: 320,
            height: 180,
            fps: 24.,
        },
    )?;
    let sequence = number(&run(s, Inspect)?["activeSequence"])?;
    run(s, ActivateSequence(sequence))?;
    assert_eq!(run(s, Inspect)?["activeSequence"], sequence);
    run(
        s,
        Aspect {
            width: 320,
            height: 180,
        },
    )?;
    let source = number(&run(s, Import(&r.join("clip.mp4")))?["items"][0])?;
    let music = number(&run(s, Import(&r.join("music.wav")))?["items"][0])?;
    let placement = Placement {
        item: source,
        at: 0.,
        duration: 1.5,
        source_in: 0.125,
        track: "V1",
        audio_track: "A1",
        audio: true,
    };
    let clips = run(s, Insert(placement))?;
    let picture = number(&clips["clips"][0])?;
    let voice = number(&clips["clips"][1])?;
    run(
        s,
        Trim {
            clip: picture,
            from_start: false,
            frames: -3,
        },
    )?;
    run(
        s,
        Move {
            clip: picture,
            track: "V1",
            at: 0.125,
        },
    )?;
    run(
        s,
        Speed {
            clip: picture,
            ratio: 1.05,
        },
    )?;
    run(
        s,
        Transition {
            clip: picture,
            frames: 3,
        },
    )?;
    run(s, Fit(picture))?;
    run(
        s,
        Transform {
            clip: picture,
            value: Motion::Scale(104.),
            at: Some(0.25),
        },
    )?;
    run(
        s,
        Transform {
            clip: picture,
            value: Motion::Position(160., 90.),
            at: None,
        },
    )?;
    run(s, TrackSubject(picture))?;
    run(
        s,
        Lut {
            clip: picture,
            path: &r.join("neutral.cube"),
        },
    )?;
    let bed = number(
        &run(
            s,
            Insert(Placement {
                item: music,
                track: "A2",
                audio_track: "A2",
                source_in: 0.,
                ..placement
            }),
        )?["clips"][0],
    )?;
    run(
        s,
        Gain {
            clip: bed,
            db: -10.,
        },
    )?;
    run(
        s,
        AudioRole {
            clip: voice,
            dialogue: true,
        },
    )?;
    run(
        s,
        AudioRole {
            clip: bed,
            dialogue: false,
        },
    )?;
    run(
        s,
        DuckSettings {
            clip: bed,
            db: -12.,
        },
    )?;
    let duck = run(s, Duck(bed))?;
    let automation = run(s, InspectAudio(bed))?;
    assert_eq!(automation["clips"][0]["clip"], bed);
    assert_eq!(automation["clips"][0]["volumeAnimated"], true);
    assert!(
        duck["clips"][0]["keyframes"]
            .as_array()
            .is_some_and(|v| v.len() >= 2)
    );
    let normalized = run(
        s,
        Normalize {
            clip: voice,
            lufs: -16.,
        },
    )?;
    assert_eq!(normalized["clips"][0]["targetLufs"], -16.);
    assert!(
        run(s, CaptionTracks)?
            .as_array()
            .unwrap()
            .iter()
            .all(|track| track["captions"].as_array().unwrap().is_empty())
    );
    run(s, Captions(&r.join("line.srt")))?;
    let tracks = run(s, CaptionTracks)?;
    assert_eq!(tracks[0]["enabled"], true);
    assert_eq!(tracks[0]["captions"][0]["text"], "A new day");
    let end = tracks[0]["captions"][0]["end"].as_f64().unwrap();
    assert!(end > 0. && end <= 2.);
    run(
        s,
        CaptionStyle {
            font: "Arial",
            size: 14.,
            color: "#FFEEAA",
            background: Some("#11131cdd"),
            center: false,
            margin: 0.08,
        },
    )?;
    assert_eq!(run(s, BurnIn(true))?["settings"]["burnCaptions"], true);
    run(s, ExportCaptions(&r.join("saved.srt")))?;
    assert!(fs::read_to_string(r.join("saved.srt"))?.contains("A new day"));
    run(s, Seek(0.5))?;
    assert_eq!(run(s, Timeline)?["playhead_s"], 0.5);
    run(
        s,
        Frame {
            path: &r.join("program.png"),
            at: 0.5,
        },
    )?;
    assert_eq!(probe(&r.join("program.png"), "v:0")?["width"], 320);
    let project = r.join("movie.fcproj");
    assert!(!s.can_suspend(&serde_json::json!({})));
    run(s, Save(&project))?;
    assert!(s.can_suspend(&serde_json::json!({})));
    assert!(!s.can_suspend(&serde_json::json!({"dialog":"Save"})));
    assert!(!s.can_suspend(&serde_json::json!({"playback":{"playing":true}})));
    let movie = r.join("movie.mp4");
    run(
        s,
        Export(Delivery {
            path: &movie,
            width: 320,
            height: 180,
            lufs: -14.,
            captions: true,
        }),
    )?;
    assert_eq!(probe(&movie, "v:0")?["codec_name"], "h264");
    assert_eq!(probe(&movie, "a:0")?["codec_name"], "aac");
    drop(session);
    let cli = inspect_sequence(&project)?;
    let mut s = Session::headless(App::Video, &r)?;
    run(&mut s, Open(&project))?;
    let seq = run(&mut s, Timeline)?;
    assert_eq!(seq["durationFrames"], 36);
    assert_eq!(cli["durationFrames"], seq["durationFrames"]);
    assert_eq!(seq["video"][0]["items"][0]["startFrame"], 3);
    assert!(
        seq["video"][0]["items"][0]["durationFrames"]
            .as_u64()
            .unwrap()
            < 36
    );
    assert_eq!(seq["video"][0]["transitions"].as_array().unwrap().len(), 1);
    assert_eq!(seq["audio"][1]["items"][0]["gainDb"], -10.);
    assert!(run(&mut s, Inspect)?["activeSequence"].is_number());
    let media = run(&mut s, MediaStatus)?;
    assert!(
        media
            .as_array()
            .is_some_and(|a| a.len() == 2 && a.iter().all(|m| m["status"] == "online"))
    );
    assert!(s.execute(Screenshot(&r.join("unused.png"))).is_err());
    assert!(s.execute(Import(&r.join("missing.mp4"))).is_err());
    Ok(())
}
#[test]
fn effectcraft_edit_and_roundtrip() -> Result<()> {
    let dir = workspace()?;
    let r = dir.path().canonicalize()?;
    let mut s = Session::headless(App::Motion, &r)?;
    run(&mut s, New("Title"))?;
    run(&mut s, Import(&r.join("still.png")))?;
    run(
        &mut s,
        Comp {
            name: "Main",
            width: 320,
            height: 180,
            fps: 24.,
            duration: 0.5,
        },
    )?;
    run(&mut s, Background("#293550"))?;
    let panel = run(
        &mut s,
        Rectangle {
            center: [160., 90.],
            size: [200., 60.],
            color: "#332222",
        },
    )?;
    assert!(panel["layer"].is_number());
    let layer = number(
        &run(
            &mut s,
            Title {
                text: "Launch",
                font: "Arial",
                x: 160.,
                y: 90.,
                size: 25.,
                color: "#ffeedd",
            },
        )?["layer"],
    )?;
    for (at, v) in [(0., 50.), (0.25, 100.)] {
        run(
            &mut s,
            Keyframe {
                layer,
                at,
                value: Motion::Scale(v),
            },
        )?;
    }
    run(
        &mut s,
        Keyframe {
            layer,
            at: 0.1,
            value: Motion::Position(160., 90.),
        },
    )?;
    let project = r.join("title.ecproj");
    assert!(!s.can_suspend(&serde_json::json!({})));
    run(&mut s, Save(&project))?;
    assert!(s.can_suspend(&serde_json::json!({})));
    drop(s);
    let mut s = Session::headless(App::Motion, &r)?;
    run(&mut s, Open(&project))?;
    assert!(run(&mut s, Inspect)?.to_string().contains("Main"));
    let movie = r.join("title.mov");
    run(
        &mut s,
        Enqueue {
            comp: "Main",
            path: &movie,
            alpha: true,
        },
    )?;
    run(&mut s, Render)?;
    let v = probe(&movie, "v:0")?;
    assert_eq!(v["codec_name"], "prores");
    assert_eq!(v["nb_frames"], "12");
    Ok(())
}
#[test]
fn photocraft_edit_and_roundtrip() -> Result<()> {
    let dir = workspace()?;
    let r = dir.path().canonicalize()?;
    let mut s = Session::headless(App::Photo, &r)?;
    run(&mut s, New("Proof"))?;
    run(&mut s, Thumbnail(&r.join("still.png")))?;
    run(
        &mut s,
        ResizePhoto {
            width: 640,
            height: 360,
        },
    )?;
    run(&mut s, Logo(&r.join("still.png")))?;
    run(
        &mut s,
        Brand {
            text: "Headline",
            font: "Arial",
            x: 18.,
            y: 48.,
            size: 24.,
            color: "#ffffff",
        },
    )?;
    let project = r.join("image.psd");
    run(&mut s, Save(&project))?;
    drop(s);
    let mut s = Session::headless(App::Photo, &r)?;
    run(&mut s, Open(&project))?;
    let info = run(&mut s, Inspect)?;
    assert!(info.to_string().contains("Title") || info.to_string().contains("Headline"));
    run(&mut s, Png(&r.join("thumb.png")))?;
    let v = probe(&r.join("thumb.png"), "v:0")?;
    assert_eq!(v["codec_name"], "png");
    assert_eq!(v["width"], 640);
    assert_eq!(v["height"], 360);
    Ok(())
}
#[test]
fn soundcraft_edit_and_roundtrip() -> Result<()> {
    let dir = workspace()?;
    let r = dir.path().canonicalize()?;
    let mut s = Session::headless(App::Sound, &r)?;
    run(&mut s, New("Mix"))?;
    run(&mut s, Music(&r.join("music.wav")))?;
    run(
        &mut s,
        Sfx {
            path: &r.join("music.wav"),
            at: 0.5,
        },
    )?;
    let doc = run(&mut s, Inspect)?;
    let track = number(&doc["tracks"][0]["id"])?;
    run(&mut s, TrackGain { track, db: -5. })?;
    let project = r.join("mix.scraft");
    assert!(!s.can_suspend(&serde_json::json!({})));
    run(&mut s, Save(&project))?;
    assert!(s.can_suspend(&serde_json::json!({})));
    drop(s);
    let mut s = Session::headless(App::Sound, &r)?;
    run(&mut s, Open(&project))?;
    let doc = run(&mut s, Inspect)?;
    assert!(doc["tracks"].as_array().is_some_and(|a| a.len() >= 2));
    let mix = r.join("mix.wav");
    run(
        &mut s,
        Bounce {
            path: &mix,
            duration: 1.5,
        },
    )?;
    let a = probe(&mix, "a:0")?;
    assert_eq!(a["sample_rate"], "48000");
    assert_eq!(a["duration"], "1.500000");
    Ok(())
}
#[test]
fn extras_create_save_reopen() -> Result<()> {
    let dir = tempdir()?;
    let r = dir.path().canonicalize()?;
    for app in [App::Vector, App::Animation] {
        let path = r.join(format!("contract.{}", app.slug()));
        let mut s = Session::headless(app, &r)?;
        run(&mut s, New("Shapes"))?;
        run(&mut s, Save(&path))?;
        assert!(path.metadata()?.len() > 0);
        drop(s);
        let mut s = Session::headless(app, &r)?;
        run(&mut s, Open(&path))?;
        assert!(!run(&mut s, Inspect)?.is_null());
    }
    Ok(())
}

#[test]
fn health_checks_the_real_mcp_command_catalog_of_each_candidate() -> Result<()> {
    let dir = tempdir()?;
    for app in APPS {
        let count = app
            .health_check(&app.cli(), dir.path())
            .with_context(|| format!("Probe {app:?}"))?;
        eprintln!("{app:?} health verified {count} known commands");
        assert!(count > 0);
    }
    Ok(())
}

#[test]
fn quick_artwork_and_two_key_scene_are_editable_and_render() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().canonicalize()?;
    for app in [App::Vector, App::Animation] {
        let mut s = Session::headless(app, &root)?;
        run(
            &mut s,
            Canvas {
                width: 320,
                height: 180,
            },
        )?;
        for oval in [false, true] {
            run(
                &mut s,
                Shape {
                    oval,
                    bounds: [if oval { 32. } else { 20. }, 40., 40., 40.],
                    radius: 8.,
                    fill: if oval { "#F367A1" } else { "#80A7EF" },
                },
            )?;
        }
        if app == App::Animation {
            run(&mut s, AnimationKey(12))?;
            run(&mut s, GoToFrame(12))?;
            run(&mut s, SelectAll)?;
            run(&mut s, Translate(160., 40.))?;
            run(&mut s, Tween { smooth: true })?;
            run(&mut s, GoToFrame(0))?;
        }
        let path = root.join(format!("artwork.{}", app.slug()));
        run(&mut s, Save(&path))?;
        drop(s);
        let mut s = Session::headless(app, &root)?;
        run(&mut s, Open(&path))?;
        run(&mut s, Inspect)?;
        if app == App::Vector {
            let svg = root.join("logo.svg");
            run(&mut s, Artwork(&svg))?;
            let bitmap = root.join("logo.png");
            run(&mut s, ArtworkPng(&bitmap))?;
            assert_eq!(probe(&bitmap, "v")?["width"], 320);
            let text = fs::read_to_string(&svg)?.to_lowercase();
            assert!(text.contains("<svg") && text.contains("80a7ef") && text.contains("f367a1"));
        } else {
            for (frame, x) in [(0, 46.), (6, 126.), (12, 206.)] {
                let file = root.join(format!("frame-{frame}.png"));
                run(&mut s, DrawFrame { frame, path: &file })?;
                let image = Command::new("ffmpeg")
                    .args(["-v", "error", "-i"])
                    .arg(&file)
                    .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"])
                    .output()?;
                assert!(image.status.success());
                assert_eq!(image.stdout.len(), 320 * 180 * 4);
                let xs = image
                    .stdout
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p[3] > 128)
                    .map(|(i, _)| i % 320)
                    .collect::<Vec<_>>();
                assert!(xs.len() > 1200, "Artwork disappeared at frame {frame}.");
                let center = xs.iter().sum::<usize>() as f64 / xs.len() as f64;
                assert!(
                    (center - x).abs() < 5.,
                    "Frame {frame} center {center}, expected {x}"
                );
            }
            let sequence = root.join("frames");
            run(&mut s, DrawFrames(&sequence))?;
            assert_eq!(fs::read_dir(sequence)?.count(), 13);
        }
    }
    Ok(())
}
