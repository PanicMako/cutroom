//! Exercise the same ACP and review transactions as the desktop client.
//! A second episode is indexed independently with new paths, pictures and
//! missing-line copy. A copied project would hide non-portable decisions.
use crate::{root, ui, verify};
use acp_client::{Agent, Manager};
use anyhow::{Context, Result, ensure};
use mcp_hub::{Action, SessionRequest};
use media_brain::{Library, hash};
use planner::{
    BrandKit, Brief, CaptionLook, Collection, EditPlan, Grade, MusicMood, Platform, SeriesKit,
    Strategy, Template,
    agent::read_plan,
    review::{self, Direction},
};
use project::{Project, save_json};
use render_farm::{Queue, Report};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use style_lib::{Feedback, Taste};

#[derive(Serialize, Deserialize)]
pub struct Exercise {
    pub mixed: PathBuf,
    pub episode: PathBuf,
    pub profile: PathBuf,
    pub original_preview: String,
    pub revised_preview: String,
    pub comment_calls: usize,
}
#[derive(Serialize, Deserialize)]
pub struct Batch {
    #[serde(flatten)]
    pub report: Report,
    pub exercise: Exercise,
}
fn task(project: &Project, action: Action, queue: &Queue) -> Result<usize> {
    let agent = Agent::new(
        "mock",
        "Scripted agent",
        ui::executable("mock-agent"),
        vec![],
    );
    let binary = ui::executable("cutroom-mcp");
    let request = SessionRequest {
        project,
        agent: &agent,
        binary: &binary,
        action,
    };
    let completed = mcp_hub::run_with_editors(
        &Manager::default(),
        request,
        &[],
        Some(queue.clone()),
        |_| false,
    )
    .with_context(|| format!("Running {action:?} for {}", project.settings.name))?;
    println!("{action:?} · {} ACP tool calls", completed.calls);
    Ok(completed.calls)
}

fn episode(source: &Path, folder: &Path) -> Result<()> {
    let nested = folder.join("new-shoot");
    fs::create_dir_all(&nested)?;
    let mut credits: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read(source.join("assets.json"))?)?;
    credits.retain(|a| a["reference_only"] != true);
    for credit in &mut credits {
        let name = credit["path"]
            .as_str()
            .context("A fixture needs a name")?
            .to_owned();
        let file = verify::safe(source, Path::new(&name))?;
        let dest = nested.join(&name);
        ensure!(
            dest.parent() == Some(nested.as_path()),
            "Unexpected fixture subfolder."
        );
        if name.ends_with(".mp4") {
            let result = Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-protocol_whitelist",
                    "file,pipe",
                    "-i",
                ])
                .arg(&file)
                .args([
                    "-vf",
                    "eq=brightness=0.025:saturation=0.90",
                    "-c:v",
                    "libx264",
                    "-crf",
                    "16",
                    "-threads",
                    "2",
                    "-c:a",
                    "copy",
                    "-map_metadata",
                    "-1",
                ])
                .arg(&dest)
                .status()?;
            ensure!(
                result.success() && hash(&file)? != hash(&dest)?,
                "Could not produce a distinct shoot."
            );
            let srt = file.with_extension("srt");
            if srt.is_file() {
                fs::copy(srt, dest.with_extension("srt"))?;
            }
        } else {
            fs::copy(&file, &dest)?;
        }
        credit["path"] = serde_json::json!(Path::new("new-shoot").join(&name));
    }
    let mut script = fs::read_to_string(source.join("script.md"))?
        .lines()
        .map(String::from)
        .collect::<Vec<_>>();
    script[3] = "Plan a week together in seconds.".into();
    fs::write(folder.join("script.md"), script.join("\n"))?;
    save_json(&folder.join("assets.json"), &credits)
}

fn portable(
    dir: &Path,
    lib: &Library,
    mixed: &EditPlan,
    rejected: &EditPlan,
    brief: &Brief,
    comment: &str,
) -> Result<Collection> {
    let mut collection = Collection::default();
    collection.add_template(Template::capture("Launch rhythm", mixed, lib, brief)?);
    collection.add_series(SeriesKit::capture("Weekly", mixed, brief)?);
    collection.add_brand(brief.look().clone());
    let path = collection.save(dir)?;
    let serialized = fs::read_to_string(path)?;
    ensure!(
        lib.media
            .iter()
            .all(|m| !serialized.contains(&m.id) && !serialized.contains(m.name()))
            && lib
                .lines
                .iter()
                .all(|line| !serialized.contains(&line.text)),
        "Template retained source material."
    );
    let mut taste = Taste::default();
    taste.learn(Feedback::Pick(&planner::observation(mixed, brief)?))?;
    taste.learn(Feedback::Reject(&planner::observation(rejected, brief)?))?;
    taste.learn(Feedback::Comment(comment))?;
    taste.save(dir)?;
    ensure!(
        taste == Taste::load(dir)?
            && taste.card.id != Taste::default().card.id
            && !fs::read_to_string(dir.join("taste.json"))?.contains(comment),
        "Personal style failed to update privately."
    );
    Collection::load(dir)
}

fn read_report(p: &Project) -> Result<Report> {
    Ok(serde_json::from_slice(&fs::read(
        p.root.join("report.json"),
    )?)?)
}
fn signed_off(
    p: &Project,
    lib: &Library,
    queue: &Queue,
) -> Result<(EditPlan, String, String, usize)> {
    task(p, Action::Storyboard, queue)?;
    task(p, Action::Preview, queue)?;
    let id = "v1";
    let original = read_plan(&p.root, id)?;
    let file = p.root.join("renders/previews/v1.mp4");
    let old = hash(&file)?;
    let other = hash(&p.root.join("renders/previews/v2.mp4"))?;
    let comment = review::add_comment(p, "user", id, 0.6, "Faster here")?;
    let calls = task(p, Action::Comment(comment.id), queue)?;
    let revised = read_plan(&p.root, id)?;
    let notes = review::comments(p)?;
    let change = notes[0].diff.as_ref().context("Missing edit details")?;
    ensure!(
        calls == 5
            && notes[0].resolved
            && !change.changes.is_empty()
            && original.beats[0].clips.len() < revised.beats[0].clips.len()
            && original.beats[1..] == revised.beats[1..]
            && original.cues() == revised.cues(),
        "The agent must act at the playhead without moving the dialogue."
    );
    let previous: Vec<render_farm::Output> =
        serde_json::from_slice(&fs::read(p.root.join("renders/previews/index.json"))?)?;
    ensure!(
        !render_farm::current(p, &revised, &previous[0]),
        "Stale preview still approved."
    );
    render_farm::refresh_preview(p, lib, &revised, queue)?;
    let new = hash(&file)?;
    let history = p.history()?;
    let previous = history
        .iter()
        .filter(|item| item["action"] == "archive_before_rebuild")
        .filter_map(|item| item["detail"]["previous"].as_str())
        .map(|dir| verify::safe(&p.root, Path::new(dir)))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        previous.iter().any(|dir| {
            dir.join("craft/film/v1-preview.fcproj").is_file()
                && hash(&dir.join("renders/previews/v1.mp4")).is_ok_and(|digest| digest == old)
        }),
        "The previous editable timeline and preview must survive an agent edit."
    );
    ensure!(
        old != new && other == hash(&p.root.join("renders/previews/v2.mp4"))?,
        "The revision did not update exactly the selected preview."
    );
    ensure!(
        review::restore(p, lib, id, Direction::Undo, "user")? == original
            && !review::comments(p)?[0].resolved,
        "Undo did not restore the original edit and comment."
    );
    ensure!(
        review::restore(p, lib, id, Direction::Redo, "user")? == revised
            && review::comments(p)?[0].resolved,
        "Redo did not restore the agent change."
    );
    let mixed = review::mix_versions(p, lib, id, ["v2", "v1", "v4"], "user")?.plan;
    verify_mix(
        &mixed,
        &read_plan(&p.root, "v2")?,
        &revised,
        &read_plan(&p.root, "v4")?,
    )?;
    println!(
        "Resolved the comment at 0.6 s · {} · undo, redo and mix verified",
        change.summary
    );
    Ok((mixed, old, new, calls))
}

fn verify_mix(mixed: &EditPlan, a: &EditPlan, b: &EditPlan, c: &EditPlan) -> Result<()> {
    let n = b.beats.len();
    ensure!(
        n >= 3
            && mixed.beats.len() == n
            && mixed.strategy == Strategy::Custom
            && mixed.beats.first() == a.beats.first()
            && mixed.beats[1..n - 1] == b.beats[1..n - 1]
            && mixed.beats.last() == c.beats.last()
            && mixed.music == b.music,
        "The mixed cut lost a source decision."
    );
    Ok(())
}

pub fn exercise() -> Result<()> {
    let dir = ui::fresh("e2e-full")?;
    let out = dir.parent().unwrap();
    println!("Full workflow in {}", dir.display());
    let queue = Queue::new(|event| {
        if event.fraction >= 1. || event.stage.starts_with("Reframing") {
            println!("{} · {}", event.id, event.stage);
        }
    });
    let fixtures = root().join("fixtures/launch-demo");
    let (p, lib) = render_farm::import(&fixtures, &dir, "mock", &queue)?;
    let brand = BrandKit {
        name: "Daylight".into(),
        captions: CaptionLook::Emphasis,
        grade: Grade::Warm,
        intro: "Meet Daylight".into(),
        outro: "Try Daylight today".into(),
        background: "#102643".into(),
        accent: "#FCDC84".into(),
        music: MusicMood::Energetic,
        ..Default::default()
    };
    let brief = Brief {
        title: "Daylight".into(),
        brand,
        full_pack: true,
        ..Default::default()
    };
    brief.save(&p)?;
    let (mixed, original_preview, revised_preview, comment_calls) = signed_off(&p, &lib, &queue)?;
    let profile = dir.join("profile");
    let library = portable(
        &profile,
        &lib,
        &mixed,
        &read_plan(&p.root, "v3")?,
        &brief,
        &review::comments(&p)?[0].text,
    )?;
    // Keep all five requested story strategies as well as the mixed and
    // adapted cuts. Restore v1 to its approved post-comment state.
    let revised = review::restore(&p, &lib, "v1", Direction::Undo, "user")?;
    ensure!(
        review::history(&p, "v1")?
            .undo
            .last()
            .is_some_and(|e| e.after == revised && e.author == "agent"),
        "The comment was lost when undoing the mix."
    );
    task(&p, Action::Export, &queue)?;
    let mut report = read_report(&p)?;
    report.project = p.root.strip_prefix(out)?.to_owned();

    let (remix, sources) = render_farm::import(&fixtures, &dir.join("remix"), "mock", &queue)?;
    Brief {
        versions: 1,
        ..brief.clone()
    }
    .save(&remix)?;
    review::save_plan(&remix, &sources, &mixed, "user", "Selected the mixed cut")?;
    task(&remix, Action::Preview, &queue)?;
    task(&remix, Action::Export, &queue)?;

    let shoot = dir.join("next-episode");
    episode(&fixtures, &shoot)?;
    let (next, _) = render_farm::import(&shoot, &dir.join("series"), "mock", &queue)?;
    let mut settings = Brief {
        versions: 1,
        full_pack: true,
        ..Default::default()
    };
    library.templates[0].apply(&mut settings)?;
    settings.series = Some(library.series[0].clone());
    settings.set_platform(Platform::LinkedIn);
    settings.title = "Daylight weekly".into();
    settings.save(&next)?;
    task(&next, Action::All, &queue)?;
    let exercise = Exercise {
        mixed: remix.root.strip_prefix(out)?.into(),
        episode: next.root.strip_prefix(out)?.into(),
        profile: profile.strip_prefix(out)?.into(),
        original_preview,
        revised_preview,
        comment_calls,
    };
    let batch = Batch { report, exercise };
    save_json(&dir.join("exercise.json"), &batch)?;
    save_json(&out.join("report.json"), &batch)?;
    println!(
        "Saved the five originals, a mixed cut and a new episode for independent verification."
    );
    Ok(())
}

pub fn verify_exercise(
    out: &Path,
    primary: &Project,
    original: &Library,
    extra: &Exercise,
) -> Result<()> {
    use media_brain::Index;
    verify_polish(primary, original)?;
    let profile = verify::safe(out, &extra.profile)?;
    let collection = Collection::load(&profile)?;
    let taste = Taste::load(&profile)?;
    ensure!(
        collection.templates.len() == 1
            && collection.series.len() == 1
            && collection.brands.len() == 1
            && (taste.picks, taste.rejections, taste.comments) == (1, 1, 1)
            && taste.card != Taste::default().card,
        "Saved template, series, brand or preferences missing."
    );
    let notes = review::comments(primary)?;
    let history = review::history(primary, "v1")?;
    let edited = read_plan(&primary.root, "v1")?;
    ensure!(
        notes.len() == 1
            && notes[0].resolved
            && notes[0].text == "Faster here"
            && notes[0].at_s == 0.6
            && notes[0].version == "v1"
            && extra.comment_calls == 5
            && history.undo.last().is_some_and(|r| r.author == "agent"
                && r.comment == Some(notes[0].id)
                && Some(&r.diff) == notes[0].diff.as_ref()
                && !r.diff.changes.is_empty()
                && r.after == edited
                && r.before.beats != r.after.beats)
            && extra.original_preview != extra.revised_preview
            && extra.revised_preview == hash(&primary.root.join("renders/previews/v1.mp4"))?,
        "Missing agent comment, revision or regenerated preview."
    );
    let mixed = Project::open(verify::safe(out, &extra.mixed)?)?;
    let episode = Project::open(verify::safe(out, &extra.episode)?)?;
    ensure!(
        primary.root != mixed.root && primary.root != episode.root && mixed.root != episode.root,
        "Expected three independent projects."
    );
    let remix = read_plan(&mixed.root, "v1")?;
    verify_mix(
        &remix,
        &read_plan(&primary.root, "v2")?,
        &edited,
        &read_plan(&primary.root, "v4")?,
    )?;
    ensure!(
        history
            .redo
            .last()
            .is_some_and(|r| r.after == remix && r.before == edited),
        "The exported mix differs from edit history."
    );
    let new = read_plan(&episode.root, "v1")?;
    let spec = Brief::load(&episode)?;
    let next = Index::open(&episode.root)?.load()?;
    ensure!(
        next.media.len() == original.media.len()
            && next.media.iter().all(|m| {
                original.by_id(&m.id).is_none()
                    && m.path.starts_with(episode.root.join("media/new-shoot"))
                    && (m.probe.fps == 0.
                        || original.media.iter().all(|old| old.sha256 != m.sha256))
            }),
        "The new shoot reused a media ID, video or source path."
    );
    ensure!(
        spec.template.as_ref() == collection.templates.first()
            && spec.series.as_ref() == collection.series.first()
            && spec.look() == &collection.brands[0]
            && new.strategy == Strategy::Custom
            && new.target.loudness_lufs == -16.
            && new.target.aspect == planner::Aspect::Square
            && new.beats.len() == remix.beats.len()
            && new.duration() == remix.duration()
            && new.beats.iter().zip(&remix.beats).all(|(a, b)| {
                let timings = |beat: &planner::Beat| {
                    beat.clips
                        .iter()
                        .filter(|c| c.picture())
                        .map(|c| (c.duration(), c.punch_in, c.transition_in))
                        .collect::<Vec<_>>()
                };
                a.duration_s == b.duration_s
                    && a.role == b.role
                    && a.captions == b.captions
                    && timings(a) == timings(b)
            }),
        "The new episode lost the selected structure, rhythm or brand."
    );
    for p in [primary, &mixed, &episode] {
        let brand = Brief::load(p)?.look().clone();
        let plan = read_plan(&p.root, "v1")?;
        ensure!(
            brand == collection.brands[0]
                && brand.grade == Grade::Warm
                && brand.captions == CaptionLook::Emphasis
                && plan.beats[0]
                    .motion_graphics
                    .iter()
                    .any(|g| g.text == brand.intro)
                && plan
                    .beats
                    .last()
                    .is_some_and(|b| b.motion_graphics.iter().any(|g| g.text == brand.outro))
                && plan.cues().iter().all(|c| c.text == c.text.to_uppercase())
                && plan
                    .music
                    .as_ref()
                    .is_some_and(|m| m.beat_sync && m.duck_db < 0.),
            "Missing brand titles, grade, captions or mix choices in {}",
            p.root.display()
        );
    }
    for p in [&mixed, &episode] {
        verify::verify_custom(p)?;
    }
    println!(
        "Verified the ACP revision, exact mix, template timing, independent media, series brand, taste, and streaming and social loudness."
    );
    Ok(())
}

/// Check the five delivered edit sessions, independently of the planner's
/// flags. A checked box alone does not demonstrate a real automation curve.
fn verify_polish(p: &Project, sources: &Library) -> Result<()> {
    use craft_adapter::{App, Intent, Session};
    use render_farm::{framing::CameraTrack, screen::Analysis};
    let expected: toml::Value = toml::from_str(include_str!("../../../fixtures/expected.toml"))?;
    let beats = expected["beats_s"]
        .as_array()
        .context("Missing beat grid.")?;
    let mut aligned = 0;
    let mut clicks = 0;
    let mut smoothed = 0;
    let credits: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read(p.root.join("assets.json"))?)?;
    for file in fs::read_dir(p.scoped(Path::new("craft/screen"))?)? {
        let path = file?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let a: Analysis = serde_json::from_slice(&fs::read(&path)?)?;
        if a.smoothed_frames == 0 {
            continue;
        }
        let movie = path.with_extension("mp4");
        let relative = movie.strip_prefix(&p.root)?;
        let info = media_brain::probe(&verify::safe(&p.root, relative)?)?;
        let source = sources
            .by_id(&a.media_id)
            .context("Missing screen recording.")?;
        ensure!(
            a.sha256 == source.sha256
                && a.smoothed_frames <= a.frames
                && info.fps == a.fps
                && (info.duration * a.fps).round() as usize == a.frames
                && hash(&movie)? != source.sha256
                && credits
                    .iter()
                    .any(|c| c["path"] == serde_json::json!(relative)
                        && c["source"].as_str().is_some_and(|s| s.contains("Smoothed"))
                        && c["license"].is_string()),
            "The smoothed screen recording has the wrong timing or provenance."
        );
        smoothed += a.smoothed_frames;
    }
    let report = read_report(p)?;
    for master in &report.pack.masters {
        let plan = read_plan(&p.root, &master.id)?;
        let music = plan.music.as_ref().context("Missing score.")?;
        let mut editor = Session::headless(App::Video, &p.root)?;
        editor.execute(Intent::Open(&verify::safe(&p.root, &master.film)?))?;
        let sequence = editor.execute(Intent::Timeline)?;
        let track = &sequence["audio"][3]["items"][0];
        let id = track["clip"].as_u64().context("Missing music bed.")?;
        let info = editor.execute(Intent::InspectAudio(id))?;
        let bed = &info["clips"][0];
        let duck = &bed["settings"]["ducking"];
        ensure!(
            bed["volumeAnimated"] == true
                && duck["enabled"] == true
                && duck["reduce_db"] == music.duck_db
                && music.duck_db < 0.,
            "{} lost the programmed ducking curve.",
            plan.id
        );
        let pictures = sequence["video"][0]["items"]
            .as_array()
            .context("Missing picture edits.")?;
        for (at, _) in plan.timeline() {
            let frame = (at * plan.target.fps).round() as i64;
            ensure!(
                music.beat_sync
                    && pictures.iter().any(|c| c["startFrame"] == frame)
                    && beats.iter().filter_map(|b| b.as_float()).any(|time| (time
                        - music.in_s
                        - at)
                        .abs()
                        <= 0.5 / plan.target.fps),
                "{} has no cut on the music beat at {at:.3} s.",
                plan.id
            );
            aligned += 1;
        }
        let path = verify::safe(&p.root, &master.film.with_extension("framing.json"))?;
        let camera: Vec<CameraTrack> = serde_json::from_slice(&fs::read(path)?)?;
        clicks += camera
            .iter()
            .filter(|t| t.keys.iter().any(|k| k.click) && t.keys.iter().any(|k| !k.click))
            .count();
    }
    ensure!(
        smoothed > 0 && clicks > 0 && aligned > 5,
        "Missing cursor smoothing, zoom or beat cuts."
    );
    println!(
        "Verified {aligned} story beats, five ducked music tracks, {clicks} click zooms and {smoothed} smoothed frames."
    );
    Ok(())
}
