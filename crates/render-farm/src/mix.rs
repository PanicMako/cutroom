use crate::Queue;
use anyhow::{Context, Result};
use craft_adapter::{App, Intent::*, Session};
use media_brain::Library;
use planner::{EditPlan, SoundKind};
use project::Project;
use std::{
    f64::consts::{PI, TAU},
    fs,
    path::{Path, PathBuf},
};

/// Procedural one-shots. The finite envelope is zero at both ends, so there
/// is no seam when these are placed on a beat or mixed into a quiet passage.
pub(crate) fn synthesize(path: &Path, kind: SoundKind) -> Result<f64> {
    let mut writer = hound::WavWriter::create(
        path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    let duration = match kind {
        SoundKind::Click => 0.075,
        SoundKind::Chime => 0.65,
        SoundKind::Whoosh => 0.28,
    };
    let mut seed = 15u32;
    let mut smooth = 0.;
    for i in 0..(duration * 48000.) as u32 {
        let t = i as f64 / 48000.;
        let phase = t / duration;
        let sample = match kind {
            SoundKind::Click => (TAU * (1200. * t - 4200. * t * t)).sin() * (-t * 80.).exp(),
            SoundKind::Chime => {
                ((TAU * 660. * t).sin() + 0.65 * (TAU * 990. * t).sin()) * 0.45 * (-t * 4.5).exp()
            }
            SoundKind::Whoosh => {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = seed as f64 / u32::MAX as f64 * 2. - 1.;
                smooth += (noise - smooth) * (0.05 + 0.3 * phase);
                smooth * (phase * PI).sin()
            }
        };
        let fade = (t * 500.).min(1.) * ((duration - t) * 50.).min(1.);
        writer.write_sample((sample * fade * 25000.) as i16)?;
    }
    writer.finalize()?;
    Ok(duration)
}
pub(crate) struct Bed {
    pub path: PathBuf,
    pub offset: f64,
    pub duck: f64,
}
pub(crate) fn build(
    project: &Project,
    library: &Library,
    plan: &EditPlan,
    queue: &Queue,
) -> Result<Option<Bed>> {
    if !App::Sound.cli().is_file() {
        return Ok(None);
    }
    let dir = project.root.join("craft/sound").join(&plan.id);
    let track = plan.music.as_ref();
    let offset = track.map_or(0., |m| m.in_s);
    let output = dir.join("mix.wav");
    let metadata = dir.join("decisions.json");
    let effects = plan
        .timeline()
        .flat_map(|(at, b)| b.sfx.iter().map(move |fx| (at + fx.at_s + offset, fx)))
        .collect::<Vec<_>>();
    if track.is_none() && effects.is_empty() {
        return Ok(None);
    }
    let signature = serde_json::to_vec(&(plan.duration(), track, &effects))?;
    let bed = Bed {
        path: output.clone(),
        offset,
        duck: track.map_or(0., |t| t.duck_db),
    };
    if output.is_file() && fs::read(&metadata).ok().as_ref() == Some(&signature) {
        return Ok(Some(bed));
    }
    // Sound saves media relative to the session folder and refuses to overwrite
    // an existing project. Finish and validate the replacement in isolation.
    let jobs = project.scoped(std::path::Path::new("craft/sound"))?;
    let scratch = tempfile::Builder::new().prefix(".mix-").tempdir_in(&jobs)?;
    let mut session = Session::headless(App::Sound, &project.root)?;
    let mut call = |op| queue.command(&mut session, op);
    call(New(&plan.id))?;
    let end = plan.duration() + offset;
    let mut levels = Vec::new();
    if let Some(music) = track {
        let media = library
            .by_id(&music.media_id)
            .context("Relink the soundtrack and retry.")?;
        call(Music(&media.path))?;
        levels.push(music.gain_db);
        let mut start = media.probe.duration;
        while start < end - 0.001 {
            call(Sfx {
                path: &media.path,
                at: start,
            })?;
            levels.push(music.gain_db);
            start += media.probe.duration;
        }
    }
    let tones = project.root.join("craft/sound/tones").join(&plan.id);
    fs::create_dir_all(&tones)?;
    let mut sounds = vec![];
    for (n, (at, fx)) in effects.iter().enumerate() {
        let path = tones.join(format!("{n}-{:?}.wav", fx.kind));
        synthesize(&path, fx.kind)?;
        sounds.push((path, *at, fx.gain_db));
    }
    for (path, at, db) in &sounds {
        queue.command(&mut session, Sfx { path, at: *at })?;
        levels.push(*db);
    }
    let doc = queue.command(&mut session, Inspect)?;
    let tracks = doc["tracks"]
        .as_array()
        .context("Open the sound session to check its tracks.")?;
    for (t, db) in tracks.iter().zip(levels) {
        let id = t["id"]
            .as_u64()
            .context("A mix track was lost. Reopen Sound.")?;
        queue.command(&mut session, TrackGain { track: id, db })?;
    }
    queue.command(&mut session, Save(&scratch.path().join("mix.scraft")))?;
    queue.command(
        &mut session,
        Bounce {
            path: &scratch.path().join("mix.wav"),
            duration: end,
        },
    )?;
    drop(session);
    let wave = scratch.path().join("mix.wav");
    let wav = hound::WavReader::open(&wave)?;
    anyhow::ensure!(wav.duration() > 0, "The new audio mix is empty.");
    drop(wav);
    project::atomic_write(&scratch.path().join("decisions.json"), &signature)?;
    let archives = jobs.join("revisions").join(&plan.id);
    fs::create_dir_all(&archives)?;
    let backup = archives.join(scratch.path().file_name().unwrap());
    let previous = dir.exists();
    if previous {
        fs::rename(&dir, &backup)?;
    }
    if let Err(error) = fs::rename(scratch.path(), &dir) {
        if previous {
            fs::rename(&backup, &dir)?;
        }
        return Err(error.into());
    }
    Ok(Some(bed))
}
