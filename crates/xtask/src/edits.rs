//! Simulate saved, manual changes through the stable adapter. Only a fresh
//! project is edited. No private project format is parsed.
use crate::{root, ui, verify};
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Intent, Session};
use media_brain::hash;
use planner::{Brief, review};
use render_farm::{
    Queue,
    publish::{self, Selection},
};
use std::{fs, path::Path, process::Command};

/// Container metadata can change on every encode. Check decoded image
/// samples or the waveform as well, depending on the requested edit.
fn samples(movie: &Path, audio: bool) -> Result<Vec<u8>> {
    let mut command = Command::new("ffmpeg");
    command.args(["-v", "error", "-nostdin", "-i"]).arg(movie);
    if audio {
        command.args([
            "-map",
            "0:a:0",
            "-ac",
            "1",
            "-ar",
            "12000",
            "-c:a",
            "pcm_s16le",
        ]);
    } else {
        command.args(["-map", "0:v:0", "-vf", "scale=192:-2", "-c:v", "rawvideo"]);
    }
    let result = command
        .args(["-f", "hash", "-hash", "sha256", "pipe:1"])
        .output()?;
    ensure!(
        result.status.success() && result.stdout.starts_with(b"SHA256="),
        "Cannot decode the edited export."
    );
    Ok(result.stdout)
}

pub fn check() -> Result<()> {
    let dir = ui::fresh("edit-check")?;
    println!("Saved edit publication in {}", dir.display());
    let queue = Queue::default();
    let (p, library) =
        render_farm::import(&root().join("fixtures/launch-demo"), &dir, "rules", &queue)?;
    let brief = Brief {
        versions: 1,
        ..Default::default()
    };
    brief.save(&p)?;
    let plans = planner::plan_versions(&library, &brief)?;
    let plan = &plans[0];
    review::save_plan(&p, &library, plan, "rules", "Planned a first cut")?;
    let previews = render_farm::previews(&p, &library, &plans, &queue)?;
    let report = render_farm::export(&p, &library, &plans, previews, &queue)?;
    let master = &report.pack.masters[0];
    let movie = p.scoped(&master.movie)?;
    let mut before = hash(&movie)?;
    let thumbnail = p.scoped(&report.pack.thumbnails[1])?;
    let old_cover = hash(&thumbnail)?;
    for selection in [
        Selection::Cover(1),
        Selection::Mix,
        Selection::Graphic(0),
        Selection::Timeline,
    ] {
        let app = match selection {
            Selection::Cover(_) => App::Photo,
            Selection::Mix => App::Sound,
            Selection::Graphic(_) => App::Motion,
            Selection::Timeline => App::Video,
        };
        let image = if app == App::Photo {
            &thumbnail
        } else {
            &movie
        };
        let baseline = samples(image, app == App::Sound)?;
        let file = p.scoped(&selection.document(plan, false).unwrap())?;
        let mut editor = Session::headless(app, &p.root)?;
        editor.execute(Intent::Open(&file))?;
        match app {
            App::Photo => {
                editor.execute(Intent::Brand {
                    text: "New release",
                    font: "Arial",
                    x: 75.,
                    y: 135.,
                    size: 80.,
                    color: "#FFFF66",
                })?;
            }
            App::Motion => {
                editor.execute(Intent::Rectangle {
                    center: [360., 420.],
                    size: [420., 120.],
                    color: "#A00ABD",
                })?;
            }
            App::Sound => {
                let doc = editor.execute(Intent::Inspect)?;
                let track = doc["tracks"][0]["id"]
                    .as_u64()
                    .context("Missing music track.")?;
                editor.execute(Intent::TrackGain { track, db: -36. })?;
            }
            App::Video => {
                let seq = editor.execute(Intent::Timeline)?;
                let clip = seq["video"][0]["items"][0]["clip"]
                    .as_u64()
                    .context("Missing picture track.")?;
                editor.execute(Intent::Transform {
                    clip,
                    value: craft_adapter::Transform::Scale(380.),
                    at: None,
                })?;
            }
            _ => unreachable!(),
        }
        let next = file.with_file_name(format!(
            "adjusted.{}",
            file.extension().unwrap().to_string_lossy()
        ));
        editor.execute(Intent::Save(&next))?;
        drop(editor);
        fs::rename(&file, file.with_extension("original"))?;
        fs::rename(next, &file)?;
        let manual = hash(&file)?;
        publish::saved(&p, plan, selection, false, &queue)?;
        ensure!(
            hash(&file)? == manual,
            "The user's saved document was overwritten."
        );
        let current = hash(&movie)?;
        ensure!(
            samples(image, app == App::Sound)? != baseline,
            "The decoded {app:?} content did not change."
        );
        if app == App::Photo {
            ensure!(
                hash(&thumbnail)? != old_cover && before == current,
                "Cover publication updated the wrong file."
            );
        } else {
            ensure!(
                before != current,
                "Saved {app:?} change did not reach the movie."
            );
        }
        before = current;
        println!("{} · applied and original retained", selection.label());
    }
    let backup = p
        .history()?
        .into_iter()
        .filter(|v| v["action"] == "publish_saved")
        .collect::<Vec<_>>();
    ensure!(
        backup.len() == 4
            && backup.iter().all(|v| v["detail"]["previous"]
                .as_str()
                .is_some_and(|s| p.root.join(s).is_dir())),
        "Missing undo copies."
    );
    verify::check_movie(&p, &library, master)?;

    // Turn captions off on a previously captioned preview. Publishing the
    // revised timeline must never resurrect its old sidecars or credits.
    let mut quiet = plan.clone();
    for beat in &mut quiet.beats {
        beat.captions = false;
    }
    review::save_plan(&p, &library, &quiet, "user", "Turned off captions")?;
    let preview = render_farm::refresh_preview(&p, &library, &quiet, &queue)?;
    let prior = media_brain::probe(&p.scoped(&preview.movie)?)?;
    publish::saved(&p, &quiet, Selection::Timeline, true, &queue)?;
    let assets: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read(p.root.join("assets.json"))?)?;
    for ext in ["srt", "vtt"] {
        let file = preview.srt.with_extension(ext);
        ensure!(
            !p.scoped(&file)?.exists()
                && assets
                    .iter()
                    .all(|record| record["path"] != serde_json::json!(file)),
            "A retired caption sidecar was still present."
        );
    }
    ensure!(
        hash(&movie)? == before
            && media_brain::probe(&p.scoped(&preview.movie)?)?.duration == quiet.duration(),
        "The preview without captions changed the existing master or lost frames."
    );
    let path = p.scoped(&preview.movie)?;
    let info = media_brain::probe(&path)?;
    ensure!(
        prior.container_duration.is_some()
            && info.container_duration == prior.container_duration
            && media_brain::analyze_visual(&path, &info)?.frames
                == (quiet.duration() * quiet.target.fps).round() as u64,
        "The saved preview changed its encoded length or frame count."
    );
    println!("Caption-free preview reopened · master retained · stale sidecars retired");
    Ok(())
}
