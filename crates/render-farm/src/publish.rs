//! Publish an editor's saved document through its public export command.
//! Work on disk under a versioned backup and roll back partial replacements
//! on error. Never overwrite the editor document itself.
use crate::{Output, Queue, Report, record_outputs};
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Delivery, Intent, Session};
use planner::{Caption, EditPlan, agent::read_plan};
use project::Project;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Selection {
    Cover(usize),
    Graphic(usize),
    Mix,
    Timeline,
}
impl Selection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cover(_) => "Update cover",
            Self::Graphic(_) => "Update graphic",
            Self::Mix => "Update mix",
            Self::Timeline => "Render saved edit",
        }
    }
    pub fn document(self, plan: &EditPlan, preview: bool) -> Option<PathBuf> {
        let id = &plan.id;
        let (w, h) = plan.target.aspect.dimensions(preview);
        Some(
            match self {
                Self::Cover(i) if i < 3 && !preview => format!("craft/photo/cover-{}.psd", i + 1),
                Self::Graphic(i) => {
                    let g = plan.beats.iter().flat_map(|b| &b.motion_graphics).nth(i)?;
                    format!("craft/motion/{id}/{w}x{h}/{:02}-{:?}.ecproj", i + 1, g.kind)
                }
                Self::Mix
                    if plan.music.is_some() || plan.beats.iter().any(|b| !b.sfx.is_empty()) =>
                {
                    format!("craft/sound/{id}/mix.scraft")
                }
                Self::Timeline => format!(
                    "craft/film/{id}{}.fcproj",
                    if preview { "-preview" } else { "" }
                ),
                _ => return None,
            }
            .into(),
        )
    }
}

pub(crate) struct Batch<'a> {
    p: &'a Project,
    archive: PathBuf,
    staged: tempfile::TempDir,
    changed: Vec<PathBuf>,
    committed: bool,
}
impl<'a> Batch<'a> {
    /// A new storyboard can replace a timeline that was hand-edited after
    /// the last render. Keep those documents along with their old exports.
    pub(crate) fn rebuild(p: &'a Project, files: &[&Path]) -> Result<Option<Self>> {
        let files = files
            .iter()
            .map(|file| {
                let relative = file.strip_prefix(&p.root).unwrap_or(file);
                ensure!(
                    relative.starts_with("craft") || relative.starts_with("renders"),
                    "Only generated files can be rebuilt."
                );
                Ok((relative, p.scoped(relative)?))
            })
            .collect::<Result<Vec<_>>>()?;
        if !files.iter().any(|(_, f)| f.is_file()) {
            return Ok(None);
        }
        let mut backup = Self::begin(p)?;
        for (relative, _) in files {
            backup.archive(relative)?;
        }
        Ok(Some(backup))
    }
    pub(crate) fn finish_rebuild(backup: Option<Self>, id: &str) -> Result<()> {
        if let Some(mut batch) = backup {
            let previous = batch.archive.strip_prefix(&batch.p.root)?;
            batch.p.record(
                "system",
                "archive_before_rebuild",
                serde_json::json!({"id":id, "previous":previous, "paths":batch.changed}),
            )?;
            batch.committed = true;
        }
        Ok(())
    }
    fn begin(p: &'a Project) -> Result<Self> {
        let folder = p.scoped(Path::new("renders/revisions"))?;
        fs::create_dir_all(&folder)?;
        Ok(Self {
            p,
            archive: tempfile::Builder::new()
                .prefix("before-")
                .tempdir_in(&folder)?
                .keep(),
            staged: tempfile::Builder::new()
                .prefix("publish-")
                .tempdir_in(folder)?,
            changed: vec![],
            committed: false,
        })
    }
    fn scratch(&self, name: &str) -> PathBuf {
        self.staged.path().join(name)
    }
    fn archive(&mut self, relative: &Path) -> Result<PathBuf> {
        ensure!(
            !self.changed.iter().any(|c| c == relative),
            "An output path is repeated."
        );
        let dest = self.p.scoped(relative)?;
        if dest.is_file() {
            let archive = self.archive.join(relative);
            fs::create_dir_all(archive.parent().unwrap())?;
            fs::rename(&dest, archive)?;
        }
        self.changed.push(relative.into());
        Ok(dest)
    }
    fn replace(&mut self, from: &Path, relative: &Path) -> Result<()> {
        ensure!(
            from.is_file() && from.metadata()?.len() > 0,
            "The editor did not write a complete replacement."
        );
        let dest = self.archive(relative)?;
        fs::rename(from, dest)?;
        Ok(())
    }
    fn commit(mut self, plan: &EditPlan, action: Selection) -> Result<()> {
        let backup = self.archive.strip_prefix(&self.p.root)?;
        self.p.record(
            "user",
            "publish_saved",
            serde_json::json!({"id":plan.id,"action":action,"previous":backup,"paths":self.changed}),
        )?;
        self.committed = true;
        Ok(())
    }
}
impl Drop for Batch<'_> {
    fn drop(&mut self) {
        if !self.committed {
            for file in self.changed.iter().rev() {
                let target = self.p.root.join(file);
                let _ = fs::remove_file(&target);
                let previous = self.archive.join(file);
                if previous.is_file() {
                    let _ = fs::rename(previous, target);
                }
            }
        }
    }
}

// The editor snaps imported SRT to its frame grid. Preserve word timing
// wherever the author hasn't moved a cue. Moving even one frame counts.
fn edited_cues(tracks: &serde_json::Value, original: &[Caption], fps: f64) -> Result<Vec<Caption>> {
    let mut captions = Vec::new();
    let same_frame = |input: f64, time: f64| {
        let imported = (input * 1000.).round() / 1000.;
        ((imported * fps).round() - time * fps).abs() < 0.0001
    };
    for track in tracks.as_array().context("Cannot read caption tracks.")? {
        if track["enabled"] == false {
            continue;
        }
        for cue in track["captions"]
            .as_array()
            .context("Cannot read captions.")?
        {
            let mut at_s = cue["start"].as_f64().context("Missing start time.")?;
            let mut end_s = cue["end"].as_f64().context("Missing end time.")?;
            let text = cue["text"].as_str().context("Missing caption text.")?;
            if let Some(prior) = original
                .iter()
                .find(|p| same_frame(p.at_s, at_s) && same_frame(p.end_s, end_s))
            {
                at_s = prior.at_s;
                end_s = prior.end_s;
            }
            if !text.trim().is_empty() {
                captions.push(Caption {
                    at_s,
                    end_s,
                    text: text.to_owned(),
                });
            }
        }
    }
    captions.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    Ok(captions)
}

fn render_cut(batch: &mut Batch<'_>, output: &Output, queue: &Queue) -> Result<()> {
    let timeline = batch.p.scoped(&output.film)?;
    let decisions: EditPlan = serde_json::from_slice(&fs::read(batch.p.scoped(&output.plan)?)?)?;
    ensure!(output.id == decisions.id, "The selected timeline moved.");
    let mut film = Session::headless(App::Video, &batch.p.root)?;
    queue.command(&mut film, Intent::Open(&timeline))?;
    let items = queue.command(&mut film, Intent::MediaStatus)?;
    ensure!(
        items
            .as_array()
            .is_some_and(|a| !a.is_empty() && a.iter().all(|s| s["status"] == "online")),
        "Relink offline clips before publishing."
    );
    let (width, height) = decisions.target.aspect.dimensions(output.preview);
    let movie = batch.scratch("render.mp4");
    let tracks = queue.command(&mut film, Intent::CaptionTracks)?;
    let captions = edited_cues(&tracks, &decisions.cues(), decisions.target.fps)?;
    queue.command(
        &mut film,
        Intent::Export(Delivery {
            path: &movie,
            width,
            height,
            lufs: decisions.target.loudness_lufs,
            captions: !captions.is_empty(),
        }),
    )?;
    let probe = media_brain::probe(&movie)?;
    ensure!(
        (probe.width, probe.height) == (width, height) && probe.duration > 0.,
        "The edited movie is incomplete."
    );
    batch.replace(&movie, &output.movie)?;
    for ext in ["srt", "vtt"] {
        let sidecar = output.srt.with_extension(ext);
        if captions.is_empty() {
            batch.archive(&sidecar)?;
        } else {
            let next = batch.scratch(&format!("captions.{ext}"));
            fs::write(&next, crate::subtitles::subtitles(&captions, ext == "vtt"))?;
            batch.replace(&next, &sidecar)?;
        }
    }
    Ok(())
}
fn cuts(p: &Project, plan: &EditPlan, preview: bool) -> Result<Vec<Output>> {
    let mut items = if preview {
        serde_json::from_slice::<Vec<Output>>(&fs::read(
            p.scoped(Path::new("renders/previews/index.json"))?,
        )?)?
    } else {
        let report: Report =
            serde_json::from_slice(&fs::read(p.scoped(Path::new("report.json"))?)?)?;
        let mut all = report.pack.masters;
        all.extend(report.pack.alternate_aspects);
        all.extend(report.pack.previews);
        all
    };
    items.retain(|o| o.id == plan.id);
    for output in &items {
        let current: EditPlan = serde_json::from_slice(&fs::read(p.scoped(&output.plan)?)?)?;
        let mut approved = plan.clone();
        approved.target.aspect = current.target.aspect;
        ensure!(
            current == approved && crate::current(p, &current, output),
            "Re-export after changing this edit."
        );
        // Only accept this cut's standard output locations. A report copied
        // into a project cannot redirect publishing to an original file.
        let mut dir =
            PathBuf::from("renders").join(if output.preview { "previews" } else { "final" });
        let mut docs = PathBuf::from("craft/film");
        if current.target.aspect != plan.target.aspect {
            let aspect = current.target.aspect.slug();
            dir.push(aspect);
            docs.push(aspect);
        }
        let id = &plan.id;
        ensure!(
            output.movie == dir.join(format!("{id}.mp4"))
                && output.srt == dir.join(format!("{id}.srt"))
                && output.film
                    == docs.join(format!(
                        "{id}{}.fcproj",
                        if output.preview { "-preview" } else { "" }
                    )),
            "Restore the original export paths before publishing."
        );
    }
    ensure!(
        !items.is_empty(),
        "Export this cut before publishing changes."
    );
    Ok(items)
}

pub fn saved(
    p: &Project,
    plan: &EditPlan,
    action: Selection,
    preview: bool,
    queue: &Queue,
) -> Result<()> {
    ensure!(
        read_plan(&p.root, &plan.id)? == *plan
            && planner::Inputs::current(p, &media_brain::Index::open(&p.root)?.load()?)?,
        "The storyboard moved. Reopen it before publishing."
    );
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(p.scoped(Path::new("publish.lock"))?)?;
    lock.try_lock()
        .context("Wait for the current publication to finish.")?;
    let relative = action
        .document(plan, preview)
        .context("Select a saved document.")?;
    let document = p.scoped(&relative)?;
    let mut batch = Batch::begin(p)?;
    let mut update = cuts(p, plan, preview)?;
    queue.event(&plan.id, action.label(), 0.05);
    match action {
        Selection::Cover(i) => {
            let mut photo = Session::headless(App::Photo, &p.root)?;
            queue.command(&mut photo, Intent::Open(&document))?;
            let png = batch.scratch("cover.png");
            queue.command(&mut photo, Intent::Png(&png))?;
            ensure!(
                media_brain::probe(&png)?.video_codec.as_deref() == Some("png"),
                "Cannot read the edited cover."
            );
            batch.replace(
                &png,
                Path::new(&format!("renders/final/thumbnail-{}.png", i + 1)),
            )?;
            update.clear();
        }
        Selection::Mix => {
            let mut sound = Session::headless(App::Sound, &p.root)?;
            queue.command(&mut sound, Intent::Open(&document))?;
            let wav = batch.scratch("mix.wav");
            let duration = plan.duration() + plan.music.as_ref().map_or(0., |m| m.in_s);
            queue.command(
                &mut sound,
                Intent::Bounce {
                    path: &wav,
                    duration,
                },
            )?;
            ensure!(
                media_brain::probe(&wav)?.duration + 0.01 >= duration,
                "This mix does not fill the timeline."
            );
            batch.replace(&wav, &relative.with_extension("wav"))?;
        }
        Selection::Graphic(_) => {
            let mut motion = Session::headless(App::Motion, &p.root)?;
            queue.command(&mut motion, Intent::Open(&document))?;
            let mov = batch.scratch("graphic.mov");
            queue.command(
                &mut motion,
                Intent::Enqueue {
                    comp: "Main",
                    path: &mov,
                    alpha: true,
                },
            )?;
            queue.command(&mut motion, Intent::Render)?;
            let info = media_brain::probe(&mov)?;
            ensure!(
                (info.width, info.height) == plan.target.aspect.dimensions(preview)
                    && info.duration > 0.,
                "Match the composition size to the timeline."
            );
            batch.replace(&mov, &relative.with_extension("mov"))?;
            update.truncate(1);
        }
        Selection::Timeline => update.truncate(1),
    }
    for (i, output) in update.iter().enumerate() {
        queue.event(
            &plan.id,
            "Rendering saved changes",
            0.15 + 0.8 * i as f32 / update.len() as f32,
        );
        render_cut(&mut batch, output, queue)?;
    }
    queue.control.check()?;
    batch.commit(plan, action)?;
    record_outputs(p)?;
    queue.event(&plan.id, "Updated export", 1.);
    Ok(())
}

#[test]
fn replanning_archives_saved_work_and_rejects_original_media() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let p = Project::create(dir.path(), Default::default())?;
    let film = Path::new("craft/film/v1.fcproj");
    let file = p.root.join(film);
    fs::write(&file, "manual")?;
    assert!(Batch::rebuild(&p, &[film, Path::new("media/original.mov")]).is_err());
    {
        let _incomplete = Batch::rebuild(&p, &[film])?;
        fs::write(&file, "partial")?;
    }
    assert_eq!(fs::read(&file)?, b"manual");
    let original = Batch::rebuild(&p, &[film])?;
    fs::write(&file, "new")?;
    Batch::finish_rebuild(original, "v1")?;
    let history = p.history()?;
    let folder = history[0]["detail"]["previous"].as_str().unwrap();
    assert_eq!(fs::read(p.root.join(folder).join(film))?, b"manual");
    assert_eq!(fs::read(file)?, b"new");
    Ok(())
}

#[test]
fn preserving_subframe_timing_does_not_reverse_manual_edits() -> Result<()> {
    let old = [Caption {
        at_s: 0.141,
        end_s: 1.606,
        text: "Before".into(),
    }];
    let track = |at: f64, enabled: bool| {
        serde_json::json!([{"enabled":enabled,"captions":[
            {"start":at,"end":1.625,"text":"After"}
        ]}])
    };
    let edit = edited_cues(&track(0.125, true), &old, 24.)?;
    assert_eq!(
        (edit[0].at_s, edit[0].end_s, edit[0].text.as_str()),
        (0.141, 1.606, "After")
    );
    let moved = edited_cues(&track(4. / 24., true), &old, 24.)?;
    assert_eq!((moved[0].at_s, moved[0].end_s), (4. / 24., 1.625));
    assert!(edited_cues(&track(0.125, false), &old, 24.)?.is_empty());
    assert!(edited_cues(&serde_json::json!([]), &old, 24.)?.is_empty());
    Ok(())
}

#[test]
fn a_partial_publication_restores_previous_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let p = Project::create(dir.path(), Default::default())?;
    let dest = Path::new("renders/final/thumbnail-2.png");
    fs::write(p.root.join(dest), "original")?;
    {
        let mut batch = Batch::begin(&p)?;
        let file = batch.scratch("new.png");
        fs::write(&file, "new")?;
        batch.replace(&file, dest)?;
        assert_eq!(fs::read(p.root.join(dest))?, b"new");
        assert!(batch.replace(&file, dest).is_err());
    }
    assert_eq!(fs::read(p.root.join(dest))?, b"original");
    Ok(())
}
