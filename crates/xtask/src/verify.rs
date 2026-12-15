//! Independent checks over the delivered files, reopened editor timeline,
//! indexed word times and decoded media. No metric is taken from report.json.
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Intent, Session};
use media_brain::{Index, Library, analyze_audio, analyze_visual, hash, probe};
use planner::{EditPlan, Track};
use project::Project;
use render_farm::{Output, Report};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn safe(root: &Path, path: &Path) -> Result<PathBuf> {
    ensure!(path.is_relative(), "Expected a project-relative path.");
    let file = root.join(path).canonicalize()?;
    ensure!(file.starts_with(root), "Output escapes the project folder.");
    Ok(file)
}

const RATE: f64 = 2000.;
fn samples(path: &Path) -> Result<Vec<f32>> {
    let pcm = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ])
        .arg(path)
        .args([
            "-vn",
            "-af",
            "highpass=f=350",
            "-ac",
            "1",
            "-ar",
            "2000",
            "-f",
            "f32le",
            "-",
        ])
        .output()?;
    ensure!(
        pcm.status.success() && !pcm.stdout.is_empty(),
        "Cannot decode the dialogue track."
    );
    Ok(pcm
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}
fn correlate(recording: &[f32], mix: &[f32], nominal: usize) -> Result<(f64, f64)> {
    let radius = (RATE * 0.24) as usize;
    let power = recording.iter().map(|v| v * v).sum::<f32>();
    ensure!(
        recording.len() > 10 && power > 0.000001,
        "The expected speech is silent."
    );
    let (mut score, mut delay) = (-1., 0.);
    for start in nominal.saturating_sub(radius)
        ..=(nominal + radius).min(mix.len().saturating_sub(recording.len()))
    {
        let Some(window) = mix.get(start..start + recording.len()) else {
            continue;
        };
        let (dot, energy) = window
            .iter()
            .zip(recording)
            .fold((0., 0.), |(dot, energy), (x, y)| {
                (dot + x * y, energy + x * x)
            });
        let similarity = dot / (energy * power).max(1e-20).sqrt();
        if similarity > score {
            score = similarity;
            delay = (start as f64 - nominal as f64) / RATE;
        }
    }
    ensure!(
        score > 0.30,
        "The exported speech does not match its original take (correlation {score:.3})."
    );
    Ok((delay, score as f64))
}
fn alignment(plan: &EditPlan, lib: &Library, movie: &Path) -> Result<f64> {
    let mix = samples(movie)?;
    let mut decoded = HashMap::new();
    let mut worst = 0f64;
    let mut checked = 0;
    for (at, beat) in plan.timeline() {
        for c in beat.clips.iter().filter(|c| c.track == Track::Voice) {
            let media = lib.by_id(&c.media_id).unwrap();
            if !decoded.contains_key(&media.id) {
                decoded.insert(media.id.clone(), samples(&media.path)?);
            }
            let original = &decoded[&media.id];
            let start = (c.in_s * RATE).round() as usize;
            let end = ((c.out_s * RATE).round() as usize).min(original.len());
            let recording = original
                .get(start..end)
                .context("Speech trim outside its audio file.")?;
            let (delay, _) =
                correlate(recording, &mix, ((at + c.offset_s) * RATE).round() as usize)?;
            let mut words = media
                .words
                .iter()
                .filter(|word| word.start >= c.in_s - 0.002 && word.end <= c.out_s + 0.002);
            if !beat.captions {
                continue;
            }
            for cap in &beat.cues {
                let mut start = None;
                let mut end = 0.;
                for token in cap.text.split_whitespace() {
                    let word = words
                        .next()
                        .context("Caption contains words absent from the take.")?;
                    ensure!(
                        word.text.to_lowercase() == token.to_lowercase(),
                        "A caption differs from its recorded words."
                    );
                    start.get_or_insert(word.start);
                    end = word.end;
                }
                let map = |s: f64| c.offset_s + (s - c.in_s) / c.speed + delay;
                worst = worst
                    .max((map(start.context("Empty caption")?) - cap.at_s).abs())
                    .max((map(end) - cap.end_s).abs());
                checked += 1;
            }
        }
    }
    ensure!(
        checked == plan.cues().len() && checked > 0,
        "Every dialogue caption must map to recorded speech."
    );
    ensure!(
        worst <= 0.100,
        "Caption alignment error {:.1} ms exceeds 100 ms.",
        worst * 1000.
    );
    Ok(worst * 1000.)
}
fn reopen(project: &Project, o: &Output, plan: &EditPlan) -> Result<()> {
    let file = safe(&project.root, &o.film)?;
    let mut session = Session::headless(App::Video, &project.root)?;
    session.execute(Intent::Open(&file))?;
    let seq = session.execute(Intent::Timeline)?;
    ensure!(
        seq["durationFrames"] == (plan.duration() * plan.target.fps).round() as u64,
        "Timeline length changed after reopening."
    );
    let pictures = plan
        .beats
        .iter()
        .flat_map(|b| &b.clips)
        .filter(|c| c.picture())
        .count();
    ensure!(
        seq["video"][0]["items"]
            .as_array()
            .is_some_and(|a| a.len() == pictures),
        "Reopened timeline lost picture edits."
    );
    let status = session.execute(Intent::MediaStatus)?;
    ensure!(
        status
            .as_array()
            .is_some_and(|a| !a.is_empty() && a.iter().all(|m| m["status"] == "online")),
        "A project source is offline."
    );
    let tmp = tempfile::tempdir_in(&project.root)?;
    let path = tmp.path().join("roundtrip.srt");
    session.execute(Intent::ExportCaptions(&path))?;
    let read = media_brain::read_srt(&path)?;
    let sidecar = safe(&project.root, &o.srt)?;
    let expected = media_brain::read_srt(&sidecar)?;
    ensure!(
        fs::read_to_string(sidecar)? == render_farm::srt(plan),
        "SRT is stale."
    );
    ensure!(
        read.len() == expected.len()
            && read.iter().zip(expected).all(|(x, y)| x.text == y.text
                && (x.start - y.start).abs() <= 0.100
                && (x.end - y.end).abs() <= 0.100),
        "Reopened captions drifted or changed."
    );
    Ok(())
}
pub(crate) fn check_movie(
    project: &Project,
    lib: &Library,
    output: &Output,
) -> Result<(EditPlan, String)> {
    let plan: EditPlan = serde_json::from_slice(&fs::read(safe(&project.root, &output.plan)?)?)?;
    plan.validate(lib)?;
    ensure!(
        plan.id == output.id,
        "The report points to another version."
    );
    let movie = safe(&project.root, &output.movie)?;
    let probe = probe(&movie)?;
    let target = &plan.target;
    ensure!(
        probe.video_codec.as_deref() == Some("h264")
            && probe.audio_codec.as_deref() == Some("aac")
            && probe.channels > 0,
        "Expected H.264 with AAC audio."
    );
    ensure!(
        (probe.width, probe.height) == target.aspect.dimensions(output.preview)
            && (probe.fps - target.fps).abs() < 0.01,
        "Wrong output resolution or frame rate."
    );
    ensure!(
        (probe.duration - target.duration_s).abs() <= 1. / target.fps + 0.001,
        "Exported duration differs from its target."
    );
    reopen(project, output, &plan)?;
    let loudness = analyze_audio(&movie, probe.channels)?
        .lufs
        .context("The export was silent.")?;
    ensure!(
        (loudness - target.loudness_lufs).abs() <= 1.,
        "Loudness {loudness:.2} LUFS misses the target."
    );
    let offset = alignment(&plan, lib, &movie)?;
    let visual = analyze_visual(&movie, &probe)?;
    ensure!(
        visual.frames == (target.fps * target.duration_s).round() as u64 && visual.contrast > 0.005,
        "Blank or incomplete movie."
    );
    let shots = style_lib::shot_lengths(&visual.cuts, visual.frames, probe.fps)?;
    let median = style_lib::median(&shots).context("No visible picture")?;
    println!(
        "{} {}×{} · {} frames · {loudness:.2} LUFS · {offset:.1} ms worst caption error · {median:.3} s median shot · reopened",
        output.movie.display(),
        probe.width,
        probe.height,
        visual.frames
    );
    if target.style_strength == 1. {
        let desired = target
            .median_shot_s
            .context("Missing pacing at full style strength")?;
        ensure!(
            (median / desired - 1.).abs() <= 0.25,
            "Median shot {median:.3}s outside ±25% of {desired}s"
        );
    }
    Ok((plan, hash(&movie)?))
}
pub fn verify(out: &Path) -> Result<()> {
    let out = out.canonicalize()?;
    let report: Report = serde_json::from_slice(&fs::read(out.join("report.json"))?)?;
    let dir = if out.join("project.toml").is_file() {
        out.clone()
    } else {
        safe(&out, &report.project)?
    };
    let project = Project::open(&dir)?;
    let lib = Index::open(&dir)?.load()?;
    let pack = &report.pack;
    ensure!(
        report.versions == 5
            && pack.masters.len() == 5
            && pack.previews.len() == 5
            && pack.thumbnails.len() == 3,
        "Expected five previews, five masters and three thumbnails."
    );
    let assets: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read(dir.join("assets.json"))?)?;
    ensure!(
        assets.iter().all(|a| a["source"].is_string()
            && a["license"].is_string()
            && a["reference_only"] != true),
        "Check provenance or reference exclusions."
    );
    for (is_preview, outputs) in [(true, &pack.previews), (false, &pack.masters)] {
        let mut hashes = HashSet::new();
        let mut plans = vec![];
        for (i, o) in outputs.iter().enumerate() {
            ensure!(
                o.id == format!("v{}", i + 1) && o.preview == is_preview,
                "Incorrect version or render phase."
            );
            let (plan, sha) = check_movie(&project, &lib, o)
                .with_context(|| format!("Checking {}", o.movie.display()))?;
            ensure!(
                assets
                    .iter()
                    .any(|a| a["path"] == serde_json::json!(o.movie)),
                "Missing movie provenance."
            );
            ensure!(hashes.insert(sha), "Duplicate encoded output.");
            ensure!(plan.strategy == planner::ALL[i], "Missing story strategy.");
            for other in &plans {
                ensure!(
                    planner::diversity(&plan, other) > planner::MIN_DIVERSITY,
                    "Versions are too similar."
                );
            }
            plans.push(plan);
        }
    }
    let mut covers = HashSet::new();
    for (i, p) in pack.thumbnails.iter().enumerate() {
        let path = safe(&dir, p)?;
        let info = probe(&path)?;
        ensure!(
            info.video_codec.as_deref() == Some("png") && (info.width, info.height) == (1280, 720),
            "Invalid cover dimensions."
        );
        ensure!(covers.insert(hash(&path)?), "Duplicate covers.");
        let mut photo = Session::headless(App::Photo, &dir)?;
        photo.execute(Intent::Open(
            &dir.join(format!("craft/photo/cover-{}.psd", i + 1)),
        ))?;
        ensure!(
            photo
                .execute(Intent::Inspect)?
                .to_string()
                .contains("Title"),
            "Cover text is no longer editable."
        );
    }
    println!(
        "Verified five distinct versions and three editable covers in {}",
        dir.display()
    );
    Ok(())
}
#[test]
fn cross_correlation_detects_out_of_tolerance_audio() -> Result<()> {
    let speech = (0..700)
        .map(|i| ((i * i) as f32 * 0.02).sin())
        .collect::<Vec<_>>();
    let mut delayed = vec![0.; 900];
    delayed.extend_from_slice(&speech);
    let (delay, confidence) = correlate(&speech, &delayed, 600)?;
    assert!(confidence > 0.9999 && (delay - 0.15).abs() < 1e-5);
    assert!(correlate(&speech, &[0.; 1800], 600).is_err());
    Ok(())
}
