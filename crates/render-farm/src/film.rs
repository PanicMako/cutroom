use crate::{Output, Queue, graphics::Layer, mix::Bed};
use anyhow::{Context, Result, ensure};
use craft_adapter::{
    App, Delivery,
    Intent::{self, *},
    Placement, Session, Transform as T,
};
use media_brain::{Library, Media};
use planner::{Clip, EditPlan, Track, Transition as Cut};
use project::Project;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

struct Editor<'a> {
    session: Session,
    queue: &'a Queue,
    items: HashMap<PathBuf, u64>,
    size: (u32, u32),
    fps: f64,
    preview: bool,
}
impl Editor<'_> {
    fn exec(&mut self, intent: Intent<'_>) -> Result<Value> {
        self.queue.command(&mut self.session, intent)
    }
    fn place(
        &mut self,
        path: &Path,
        track: &str,
        at: f64,
        source_in: f64,
        duration: f64,
    ) -> Result<u64> {
        let item = if let Some(&item) = self.items.get(path) {
            item
        } else {
            let item = self.exec(Import(path))?["items"][0]
                .as_u64()
                .context("Relink the missing media in Video.")?;
            self.items.insert(path.to_owned(), item);
            item
        };
        let clips = self.exec(Insert(Placement {
            item,
            track,
            audio_track: track,
            at,
            source_in,
            duration,
            audio: track.starts_with('A'),
        }))?;
        clips["clips"][0]
            .as_u64()
            .context("Video could not place a clip. Check its source range.")
    }
    fn insert(&mut self, m: &Media, c: &Clip, at: f64) -> Result<()> {
        let track = match c.track {
            Track::ARoll | Track::BRoll => "V1",
            Track::Overlay => "V2",
            Track::Music => "A2",
            Track::Sfx => "A3",
            Track::Voice => "A1",
        };
        let path = m.source(self.preview && c.picture());
        let clip = self.place(path, track, at + c.offset_s, c.in_s, c.out_s - c.in_s)?;
        if c.speed != 1. {
            self.exec(Speed {
                clip,
                ratio: c.speed,
            })?;
        }
        if track.starts_with('A') {
            if c.track == Track::Voice {
                self.exec(AudioRole {
                    clip,
                    dialogue: true,
                })?;
                self.exec(Normalize { clip, lufs: -16. })?;
            }
            if c.gain_db != 0. {
                self.exec(Gain {
                    clip,
                    db: c.gain_db,
                })?;
            }
            return Ok(());
        }
        let (w, h) = (self.size.0 as f64, self.size.1 as f64);
        let source = if path == m.path {
            m.probe.clone()
        } else {
            media_brain::probe(path)?
        };
        self.exec(Fit(clip))?;
        let fit = (w / source.width as f64).min(h / source.height as f64);
        if c.track == Track::Overlay {
            let scale = h.min(w) * 0.13 / source.width as f64;
            self.exec(Transform {
                clip,
                value: T::Scale(100. * scale),
                at: None,
            })?;
            self.exec(Transform {
                clip,
                value: T::Position(w * 0.89, h * 0.14),
                at: None,
            })?;
        } else if c.punch_in != 1. {
            self.exec(Transform {
                clip,
                value: T::Scale(100. * fit * c.punch_in),
                at: None,
            })?;
        }
        if matches!(c.transition_in, Cut::Dissolve | Cut::Whip | Cut::Zoom) {
            let frames = ((c.duration() * self.fps / 3.) as u32).clamp(1, 6);
            self.exec(Transition { clip, frames })?;
        }
        Ok(())
    }
    fn duck(&mut self, clip: u64, dialogue: bool, depth: f64) -> Result<()> {
        self.exec(AudioRole {
            clip,
            dialogue: false,
        })?;
        if dialogue && depth < 0. {
            self.exec(DuckSettings { clip, db: depth })?;
            self.exec(Duck(clip))?;
        }
        Ok(())
    }
    /// Video can mix an editable bed directly when Sound is not installed.
    /// Keep the effects separate so only the music ducks under dialogue.
    fn mix_in_video(
        &mut self,
        project: &Project,
        library: &Library,
        plan: &EditPlan,
        dialogue: bool,
    ) -> Result<()> {
        if let Some(track) = &plan.music {
            let source = library
                .by_id(&track.media_id)
                .context("Relink the soundtrack and retry.")?;
            let (mut at, mut offset) = (0., track.in_s);
            while at + 0.5 / self.fps < plan.duration() {
                let span = (source.probe.duration - offset).min(plan.duration() - at);
                ensure!(
                    span > 0.,
                    "The soundtrack is empty. Choose another audio clip."
                );
                let clip = self.place(&source.path, "A4", at, offset, span)?;
                self.exec(Gain {
                    clip,
                    db: track.gain_db,
                })?;
                self.duck(clip, dialogue, track.duck_db)?;
                at += span;
                offset = 0.;
            }
        }
        let dir = project.root.join("craft/sound/tones").join(&plan.id);
        for (n, (at, fx)) in plan
            .timeline()
            .flat_map(|(at, b)| b.sfx.iter().map(move |fx| (at + fx.at_s, fx)))
            .enumerate()
        {
            std::fs::create_dir_all(&dir)?;
            let path = dir.join(format!("{n}-{:?}.wav", fx.kind));
            let duration = crate::mix::synthesize(&path, fx.kind)?.min(plan.duration() - at);
            let clip = self.place(&path, "A3", at, 0., duration)?;
            self.exec(Gain {
                clip,
                db: fx.gain_db,
            })?;
        }
        Ok(())
    }
}

pub(crate) fn build(
    project: &Project,
    library: &Library,
    plan: &EditPlan,
    output: &Output,
    graphics: &[Layer],
    bed: Option<&Bed>,
    queue: &Queue,
) -> Result<()> {
    let (width, height) = plan.target.aspect.dimensions(output.preview);
    let fps = plan.target.fps;
    let live = queue.live(&plan.id).filter(|_| output.preview);
    let mut s = Editor {
        session: match live {
            Some(endpoint) => Session::bridge(endpoint, &project.root)?,
            None => Session::headless(App::Video, &project.root)?,
        },
        queue,
        items: HashMap::new(),
        size: (width, height),
        fps,
        preview: output.preview,
    };
    if live.is_some() {
        let current = s.exec(Inspect)?;
        ensure!(
            current["dirty"] == false && current["activeSequence"].is_null(),
            "Video has a document open. Save it and turn off Live to render separately."
        );
        queue.event(&plan.id, "Building the timeline in Video", 0.46);
    } else {
        s.exec(New(&plan.id))?;
    }
    s.exec(Sequence {
        name: plan.strategy.title(),
        width,
        height,
        fps,
    })?;
    let mut dialogue = false;
    for (at, beat) in plan.timeline() {
        for c in &beat.clips {
            let source = library
                .by_id(&c.media_id)
                .context("Relink this source in Video.")?;
            s.insert(source, c, at)
                .with_context(|| format!("Placing {} at {:.2}s", source.name(), at + c.offset_s))?;
            dialogue |= c.track == Track::Voice;
        }
    }
    for layer in graphics {
        s.place(&layer.path, "V3", layer.at, 0., layer.duration)?;
    }
    if let Some(mix) = bed {
        let clip = s.place(&mix.path, "A4", 0., mix.offset, plan.duration())?;
        s.duck(clip, dialogue, mix.duck)?;
    } else {
        s.mix_in_video(project, library, plan, dialogue)?;
    }
    let captions = !plan.cues().is_empty();
    if captions {
        let sidecar = project.root.join(&output.srt);
        project::atomic_write(&sidecar, crate::srt(plan).as_bytes())?;
        project::atomic_write(&sidecar.with_extension("vtt"), crate::vtt(plan).as_bytes())?;
        s.exec(Captions(&sidecar))?;
        s.exec(CaptionStyle {
            font: "Arial",
            // Caption style units are pixels at 1080 lines, even in previews.
            size: if width < height { 32. } else { 52. },
            color: "#ffffff",
        })?;
        s.exec(BurnIn(true))?;
    }
    let seq = s.exec(Timeline)?;
    let count = seq["durationFrames"]
        .as_u64()
        .context("Check the sequence length in Video.")?;
    ensure!(
        count == (plan.duration() * fps).round() as u64,
        "Expected {} frames, found {count}. Check the last clip.",
        plan.duration() * fps
    );
    s.exec(Save(&project.root.join(&output.film)))?;
    if live.is_some() {
        // Keep interactive playback available while a separate process encodes.
        project.record(
            "system",
            "live_preview",
            serde_json::json!({"id":plan.id,"frames":count}),
        )?;
        s.session = Session::headless(App::Video, &project.root)?;
        s.exec(Open(&project.root.join(&output.film)))?;
    }
    queue.event(
        &plan.id,
        if output.preview {
            "Rendering preview"
        } else {
            "Rendering master"
        },
        0.68,
    );
    let movie = project.root.join(&output.movie);
    s.exec(Export(Delivery {
        path: &movie,
        width,
        height,
        lufs: plan.target.loudness_lufs,
        captions,
    }))?;
    ensure!(
        movie.is_file(),
        "The movie was not written. Choose a writable export folder."
    );
    Ok(())
}

pub fn frame(project: &Project, film: &Path, at: f64, path: &Path, queue: &Queue) -> Result<()> {
    let mut session = Session::headless(App::Video, &project.root)?;
    queue.command(&mut session, Open(&project.root.join(film)))?;
    queue.command(&mut session, Frame { path, at })?;
    Ok(())
}
