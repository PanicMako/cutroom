use crate::{Output, Queue, graphics::Layer, mix::Bed};
use anyhow::{Context, Result, ensure};
use craft_adapter::{
    App, Delivery,
    Intent::{self, *},
    Placement, Session, Transform as T,
};
use media_brain::{Library, Media};
use planner::{Brief, CaptionLook, Clip, EditPlan, Track, Transition as Cut};
use project::Project;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

struct Editor<'a> {
    project: &'a Project,
    session: Session,
    queue: &'a Queue,
    items: HashMap<PathBuf, u64>,
    size: (u32, u32),
    fps: f64,
    preview: bool,
    lut: Option<PathBuf>,
    camera: Vec<crate::framing::CameraTrack>,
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
        let prepared =
            crate::screen::prepare(self.project, m, c, self.preview, self.fps, self.queue)?;
        let (path, source_in) = if let Some(screen) = &prepared {
            (screen.path.as_path(), 0.)
        } else {
            (m.source(self.preview && c.picture()), c.in_s)
        };
        let clip = self.place(path, track, at + c.offset_s, source_in, c.out_s - c.in_s)?;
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
        } else {
            let start = at + c.offset_s;
            let dimensions = (source.width, source.height);
            let keys = crate::framing::timed_keys(
                &m.visual,
                c,
                self.size,
                dimensions,
                self.fps,
                prepared.as_ref().map(|p| p.clock.as_slice()),
            );
            let animate_scale = keys.iter().any(|k| (k.scale - keys[0].scale).abs() > 0.001);
            for (n, key) in keys.iter().enumerate() {
                if n == 0 || animate_scale {
                    self.exec(Transform {
                        clip,
                        value: T::Scale(key.scale),
                        at: animate_scale.then_some(start + key.time),
                    })?;
                }
                self.exec(Transform {
                    clip,
                    value: T::Position(key.x, key.y),
                    at: (keys.len() > 1).then_some(start + key.time),
                })?;
            }
            self.camera.push(crate::framing::CameraTrack {
                media_id: m.id.clone(),
                source: dimensions,
                at: start,
                keys,
            });
            if let Some(path) = self.lut.clone() {
                self.exec(Lut { clip, path: &path })?;
            }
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
    sources: Sources<'_>,
    queue: &Queue,
) -> Result<()> {
    let (width, height) = plan.target.aspect.dimensions(output.preview);
    let brief = Brief::load(project)?;
    let kit = brief.look();
    let fps = plan.target.fps;
    let live = queue.live(&plan.id).filter(|_| output.preview);
    let mut s = Editor {
        project,
        session: match live {
            Some(endpoint) => Session::bridge(endpoint, &project.root)?,
            None => Session::headless(App::Video, &project.root)?,
        },
        queue,
        items: HashMap::new(),
        size: (width, height),
        fps,
        preview: output.preview,
        lut: crate::grade::for_kit(project, kit)?,
        camera: vec![],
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
            if sources.narration.is_some() && c.track == Track::Voice {
                continue;
            }
            let source = library
                .by_id(&c.media_id)
                .context("Relink this source in Video.")?;
            s.insert(source, c, at)
                .with_context(|| format!("Placing {} at {:.2}s", source.name(), at + c.offset_s))?;
            dialogue |= c.track == Track::Voice;
        }
    }
    if let Some(voice) = sources.narration {
        let clip = s.place(voice, "A1", 0., 0., plan.duration())?;
        s.exec(AudioRole {
            clip,
            dialogue: true,
        })?;
        s.exec(Normalize { clip, lufs: -16. })?;
        dialogue = true;
    }
    for layer in sources.graphics {
        s.place(&layer.path, "V3", layer.at, 0., layer.duration)?;
    }
    if let Some(mix) = sources.bed {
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
        let background = format!("{}dd", kit.background);
        let emphatic = kit.captions == CaptionLook::Emphasis;
        let font_size = match (width.cmp(&height), emphatic) {
            (std::cmp::Ordering::Less, true) => 38.,
            (std::cmp::Ordering::Less, false) => 30.,
            (std::cmp::Ordering::Equal, true) => 54.,
            (std::cmp::Ordering::Equal, false) => 40.,
            (_, true) => 68.,
            (_, false) => 52.,
        };
        s.exec(CaptionStyle {
            font: &kit.caption_font,
            // Caption style units are pixels at 1080 lines, even in previews.
            size: font_size,
            color: if emphatic {
                &kit.accent
            } else {
                &kit.foreground
            },
            background: (kit.captions != CaptionLook::Minimal).then_some(&background),
            center: kit.captions == CaptionLook::Center,
            margin: if width < height { 0.18 } else { 0.08 },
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
    project::save_json(
        &project
            .root
            .join(&output.film)
            .with_extension("framing.json"),
        &s.camera,
    )?;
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

pub(crate) struct Sources<'a> {
    pub graphics: &'a [Layer],
    pub bed: Option<&'a Bed>,
    pub narration: Option<&'a Path>,
}

pub fn frame(project: &Project, film: &Path, at: f64, path: &Path, queue: &Queue) -> Result<()> {
    let mut session = Session::headless(App::Video, &project.root)?;
    queue.command(&mut session, Open(&project.root.join(film)))?;
    queue.command(&mut session, Frame { path, at })?;
    Ok(())
}
