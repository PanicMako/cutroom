//! Independent checks over the delivered files, reopened editor timeline,
//! indexed word times and decoded media. No metric is taken from report.json.
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Intent, Session};
use media_brain::{Index, Library, analyze_audio, analyze_visual, hash, probe};
use planner::{Aspect, Brief, EditPlan, Reframe, Track};
use project::Project;
use render_farm::{Output, Report};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn safe(root: &Path, path: &Path) -> Result<PathBuf> {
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
    let vtt = safe(&project.root, &o.srt.with_extension("vtt"))?;
    ensure!(
        fs::read_to_string(vtt)? == render_farm::vtt(plan),
        "WebVTT is stale."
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
    let mut approved = planner::agent::read_plan(&project.root, &plan.id)?;
    if !output.preview && output.movie.parent() != Some(Path::new("renders/final")) {
        approved.target.aspect = plan.target.aspect;
    }
    ensure!(
        plan == approved && render_farm::current(project, &plan, output),
        "The rendered decisions differ from the approved storyboard or brand."
    );
    camera(project, lib, output, &plan)?;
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
    ensure!(
        probe
            .container_duration
            .is_some_and(|d| (d - target.duration_s).abs() <= 1. / target.fps + 0.001),
        "Container duration differs from its target."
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
pub fn authorship(out: &Path) -> Result<()> {
    let out = out.canonicalize()?;
    let report: Report = serde_json::from_slice(&fs::read(out.join("report.json"))?)?;
    let project = Project::open(safe(&out, &report.project)?)?;
    ensure!(
        !matches!(
            report.agent.as_str(),
            "" | "auto" | "mock" | "rules" | "mock-agent"
        ) && report.agent == project.settings.agent
            && report.versions == 5,
        "Choose an authenticated external agent for all five edits."
    );
    let lib = Index::open(&project.root)?.load()?;
    let brief = Brief::load(&project)?;
    let baseline = planner::plan_versions(&lib, &brief)?;
    let history = project.history()?;
    let writes: Vec<_> = history
        .iter()
        .filter(|h| h["action"] == "write_plan")
        .collect();
    ensure!(
        baseline.len() == 5
            && writes.len() >= 5
            && writes.iter().all(|h| {
                let evidence = &h["detail"]["planning"];
                h["actor"] == "agent"
                    && evidence["source"] == "direct"
                    && evidence["index_read"] == true
                    && evidence["brief_read"] == true
                    && evidence["validated"] == true
                    && matches!(evidence["notation"].as_str(), Some("compact" | "full"))
            }),
        "Every version must be authored and validated directly, without rule candidates."
    );
    for rule in baseline {
        let saved = planner::agent::read_plan(&project.root, &rule.id)?;
        let row = writes
            .iter()
            .rev()
            .find(|h| h["detail"]["id"] == rule.id)
            .context("The agent did not write a requested version.")?;
        let difference = planner::diversity(&saved, &rule);
        ensure!(
            row["detail"]["after"] == serde_json::to_value(&saved)?
                && saved.strategy == rule.strategy
                && difference > 0.,
            "{} must differ in story order or picture choices, not only wording or timing.",
            rule.id
        );
        println!(
            "{} · {} · validated direct write · {} beats · structural distance from offline plan {difference:.3}",
            report.agent,
            saved.id,
            saved.beats.len()
        );
    }
    Ok(())
}
pub fn verify(out: &Path) -> Result<()> {
    let out = out.canonicalize()?;
    let bytes = fs::read(out.join("report.json"))?;
    let report: Report = serde_json::from_slice(&bytes)?;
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
    verify_pack(&project, &lib, &report, &assets)?;
    if out.file_name().is_some_and(|s| s == "e2e-full")
        || serde_json::from_slice::<serde_json::Value>(&bytes)?
            .get("exercise")
            .is_some()
    {
        let batch: crate::full::Batch = serde_json::from_slice(&bytes)?;
        ensure!(
            batch.report.pack.full && batch.report.agent == "mock",
            "Expected a complete ACP exercise."
        );
        crate::full::verify_exercise(&out, &project, &lib, &batch.exercise)?;
    }
    println!(
        "Verified five distinct versions and three editable covers in {}",
        dir.display()
    );
    Ok(())
}
pub(crate) fn verify_custom(p: &Project) -> Result<()> {
    let lib = Index::open(&p.root)?.load()?;
    let report: Report = serde_json::from_slice(&fs::read(p.root.join("report.json"))?)?;
    ensure!(
        report.pack.full
            && report.versions == 1
            && report.pack.previews.len() == 1
            && report.pack.masters.len() == 1
            && report.pack.thumbnails.len() == 3,
        "Missing custom cut files."
    );
    for (preview, output) in [
        (true, &report.pack.previews[0]),
        (false, &report.pack.masters[0]),
    ] {
        let (plan, _) = check_movie(p, &lib, output)?;
        ensure!(
            plan.id == "v1"
                && plan.strategy == planner::Strategy::Custom
                && output.preview == preview,
            "Custom cut was replaced."
        );
    }
    let assets: Vec<_> = serde_json::from_slice(&fs::read(p.root.join("assets.json"))?)?;
    verify_pack(p, &lib, &report, &assets)
}
fn verify_pack(
    project: &Project,
    lib: &Library,
    report: &Report,
    assets: &[serde_json::Value],
) -> Result<()> {
    let dir = &project.root;
    let pack = &report.pack;
    let brief = Brief::load(project)?;
    ensure!(
        report.versions == brief.versions
            && pack.full == brief.full_pack
            && pack.metadata.len() == report.versions,
        "The delivery is missing requested formats or copy."
    );
    let registered = assets
        .iter()
        .map(|item| {
            let path = item["path"].as_str().context("Missing asset path.")?;
            ensure!(
                item["source"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty())
                    && item["license"]
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty())
                    && item["reference_only"] != true
                    && !path
                        .replace('\\', "/")
                        .split('/')
                        .any(|part| part == "style-ref"),
                "Missing asset rights or forbidden reference material."
            );
            Ok(PathBuf::from(path))
        })
        .collect::<Result<HashSet<_>>>()?;
    for source in &lib.media {
        let path = source.path.strip_prefix(dir)?;
        ensure!(
            path.starts_with("media")
                && registered.contains(path)
                && hash(&safe(dir, path)?)? == source.sha256,
            "An original is missing, changed or unlicensed."
        );
    }
    let mut files = HashSet::new();
    for output in pack
        .previews
        .iter()
        .chain(&pack.masters)
        .chain(&pack.alternate_aspects)
    {
        for path in [
            &output.movie,
            &output.plan,
            &output.film,
            &output.srt,
            &output.srt.with_extension("vtt"),
            &output.film.with_extension("framing.json"),
            &output.plan.with_extension("brand.json"),
        ] {
            ensure!(
                registered.contains(path) && files.insert(safe(dir, path)?),
                "Unregistered or reused output {}",
                path.display()
            );
        }
    }
    let mut expected = HashSet::new();
    for (master, metadata) in pack.masters.iter().zip(&pack.metadata) {
        let plan = planner::agent::read_plan(dir, &master.id)?;
        ensure!(
            master.movie == Path::new(&format!("renders/final/{}.mp4", plan.id))
                && plan.target.aspect == brief.aspect
                && plan.target.loudness_lufs == brief.loudness_lufs,
            "Primary delivery differs from the brief."
        );
        if pack.full {
            for aspect in [Aspect::Wide, Aspect::Portrait, Aspect::Square] {
                if aspect != plan.target.aspect {
                    expected.insert((master.id.clone(), aspect));
                }
            }
        }
        publishing(project, lib, &plan, &brief, metadata, &registered)?;
    }
    let mut unique = HashSet::new();
    for alternate in &pack.alternate_aspects {
        let (plan, digest) = check_movie(project, lib, alternate)
            .with_context(|| format!("Checking {}", alternate.movie.display()))?;
        let a = plan.target.aspect;
        ensure!(
            !alternate.preview
                && expected.remove(&(alternate.id.clone(), a))
                && alternate.movie
                    == Path::new(&format!("renders/final/{}/{}.mp4", a.slug(), alternate.id))
                && unique.insert(digest),
            "Repeated or unexpected aspect ratio."
        );
    }
    ensure!(expected.is_empty(), "Missing aspect ratios: {expected:?}");
    let mut covers = HashSet::new();
    for (i, p) in pack.thumbnails.iter().enumerate() {
        let path = safe(dir, p)?;
        let info = probe(&path)?;
        ensure!(
            info.video_codec.as_deref() == Some("png") && (info.width, info.height) == (1280, 720),
            "Invalid cover dimensions."
        );
        ensure!(covers.insert(hash(&path)?), "Duplicate covers.");
        let doc = PathBuf::from(format!("craft/photo/cover-{}.psd", i + 1));
        ensure!(
            registered.contains(p) && registered.contains(&doc),
            "Missing cover provenance."
        );
        let mut photo = Session::headless(App::Photo, dir)?;
        photo.execute(Intent::Open(&safe(dir, &doc)?))?;
        ensure!(
            photo
                .execute(Intent::Inspect)?
                .to_string()
                .contains("Title"),
            "Cover text is no longer editable."
        );
    }
    println!(
        "Verified {} alternate masters, {} publishing packs, SRT, VTT, framing and source rights",
        pack.alternate_aspects.len(),
        pack.metadata.len()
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

/// Check the final geometric placement independently of the interpolation
/// algorithm. Both edges of each axis must be covered and the tracked point
/// visible even when panning is limited by the edge of a source image.
fn camera(project: &Project, lib: &Library, output: &Output, plan: &EditPlan) -> Result<()> {
    let path = safe(&project.root, &output.film.with_extension("framing.json"))?;
    let tracks: Vec<render_farm::framing::CameraTrack> = serde_json::from_slice(&fs::read(path)?)?;
    let pictures = plan
        .timeline()
        .flat_map(|(at, b)| {
            b.clips
                .iter()
                .filter(|c| c.picture())
                .map(move |c| (at + c.offset_s, c))
        })
        .collect::<Vec<_>>();
    ensure!(tracks.len() == pictures.len(), "Missing reframe track.");
    let (width, height) = plan.target.aspect.dimensions(output.preview);
    for ((at, clip), track) in pictures.into_iter().zip(tracks) {
        let source = lib
            .by_id(&clip.media_id)
            .context("Missing reframed source.")?;
        let path = source.source(output.preview);
        let dimensions = if path == source.path {
            (source.probe.width, source.probe.height)
        } else {
            let info = probe(path)?;
            (info.width, info.height)
        };
        ensure!(
            track.media_id == clip.media_id
                && (track.at - at).abs() < 0.001
                && track.source == dimensions
                && track.keys.first().is_some_and(|k| k.time == 0.)
                && track
                    .keys
                    .windows(2)
                    .all(|pair| pair[0].time < pair[1].time),
            "The camera track does not match its picture."
        );
        for k in &track.keys {
            ensure!(
                k.time < clip.duration() && k.scale > 0.,
                "Camera time or scale outside the shot."
            );
            if clip.reframe == Reframe::None {
                continue;
            }
            for (center, extent, source, focus) in [
                (k.x, width, dimensions.0, k.focus[0]),
                (k.y, height, dimensions.1, k.focus[1]),
            ] {
                let source_size = f64::from(source) * k.scale / 100.;
                let screen = center + (focus - 0.5) * source_size;
                ensure!(
                    (0.0..=1.).contains(&focus)
                        && center - source_size * 0.5 <= 0.01
                        && center + source_size * 0.5 >= f64::from(extent) - 0.01
                        && screen >= -0.01
                        && screen <= f64::from(extent) + 0.01,
                    "The camera cropped out the subject or exposed an empty edge."
                );
            }
            if k.click {
                let fit = (f64::from(width) / f64::from(dimensions.0))
                    .max(f64::from(height) / f64::from(dimensions.1));
                ensure!(
                    clip.reframe == Reframe::FollowCursor
                        && k.scale > 120. * fit
                        && source.visual.clicks.iter().any(|p| {
                            (p.at - (clip.in_s + k.time * clip.speed)).abs() < 0.55
                                && (p.x - k.focus[0]).hypot(p.y - k.focus[1]) < 0.03
                        }),
                    "Missing cursor zoom at the recorded click."
                );
            }
        }
    }
    Ok(())
}

fn publishing(
    project: &Project,
    lib: &Library,
    plan: &EditPlan,
    brief: &Brief,
    metadata: &Path,
    registered: &HashSet<PathBuf>,
) -> Result<()> {
    use render_farm::publishing::Copy;
    let dir = PathBuf::from("renders/final/publish").join(&plan.id);
    ensure!(
        metadata == dir.join("metadata.json") && registered.contains(metadata),
        "Missing publishing metadata."
    );
    let copy: Copy = serde_json::from_slice(&fs::read(safe(&project.root, metadata)?)?)?;
    ensure!(
        copy == Copy::from_plan(project, lib, plan, brief)
            && !copy.title.trim().is_empty()
            && !copy.description.trim().is_empty()
            && !copy.hashtags.is_empty()
            && copy
                .hashtags
                .iter()
                .all(|s| s.starts_with('#') && s.len() > 1 && !s.contains(' '))
            && copy.chapters.len() == plan.beats.len()
            && copy
                .chapters
                .iter()
                .zip(plan.timeline())
                .all(|(c, (at, _))| !c.title.trim().is_empty() && (at - c.start_s).abs() < 0.001),
        "Publishing text differs from the approved story."
    );
    let tags = copy.hashtags.join(" ");
    let chapters = copy.chapter_text();
    let post = format!(
        "{}\n\n{}\n\n{tags}\n\n{chapters}",
        copy.title, copy.description
    );
    for (name, text) in [
        ("title", &copy.title),
        ("description", &copy.description),
        ("hashtags", &tags),
        ("chapters", &chapters),
        ("post", &post),
    ] {
        let path = dir.join(format!("{name}.txt"));
        ensure!(
            registered.contains(&path) && fs::read_to_string(safe(&project.root, &path)?)? == *text,
            "Missing or stale {name} file for {}.",
            plan.id
        );
    }
    Ok(())
}

pub(crate) fn check_edition(p: &Project, folder: &Path, source: &Path) -> Result<()> {
    let edition: render_farm::edition::Edition =
        serde_json::from_slice(&fs::read(folder.join("edition.json"))?)?;
    let original = planner::agent::read_plan(&p.root, "v1")?;
    let before = original.cues();
    let recording = hash(source)?;
    ensure!(
        edition.outputs.len() == 3
            && edition.language.as_deref() == Some("es")
            && edition.version == "v1"
            && edition.recording_sha256.as_ref() == Some(&recording),
        "Wrong edition, recording or language."
    );
    let assets: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read(p.root.join("assets.json"))?)?;
    ensure!(
        assets.iter().any(|a| a["source_sha256"] == recording
            && a["consent"] == true
            && a["license"].is_string())
            && p.history()?
                .iter()
                .any(|event| event["action"] == "authorize_narration"
                    && event["actor"] == "user"
                    && event["detail"]["recording_sha256"] == recording),
        "Recording lacks permission or attribution."
    );
    let speech = samples(source)?;
    let mut aspects = HashSet::new();
    for output in &edition.outputs {
        let decision: EditPlan = serde_json::from_slice(&fs::read(safe(&p.root, &output.plan)?)?)?;
        let cues = decision.cues();
        ensure!(
            cues.len() == before.len()
                && !cues.is_empty()
                && cues
                    .iter()
                    .zip(&before)
                    .all(|(a, b)| a.text != b.text && a.at_s == b.at_s && a.end_s == b.end_s)
                && aspects.insert(decision.target.aspect),
            "Translation changed cue timing or repeated an aspect."
        );
        let movie = safe(&p.root, &output.movie)?;
        let video = probe(&movie)?;
        ensure!(
            movie.starts_with(folder)
                && (video.width, video.height) == decision.target.aspect.dimensions(false)
                && (video.duration - decision.duration()).abs() < 0.045
                && video
                    .container_duration
                    .is_some_and(|d| (d - decision.duration()).abs() < 0.045)
                && analyze_audio(&movie, video.channels)?
                    .lufs
                    .is_some_and(|lu| (lu - decision.target.loudness_lufs).abs() <= 1.),
            "The alternate recording changed the delivery format or missed the loudness target."
        );
        let (delay, score) = correlate(&speech, &samples(&movie)?, 0)?;
        ensure!(
            score > 0.6 && delay.abs() < 0.1,
            "The alternate dialogue does not match the authorized recording."
        );
        reopen(p, output, &decision)?;
    }
    Ok(())
}
