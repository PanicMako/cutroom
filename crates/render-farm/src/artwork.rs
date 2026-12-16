//! Native, editable artwork and two-key motion studies. The saved document
//! and its exports are minted together in a fresh project-local directory.
use crate::{Queue, record_outputs};
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Intent, Session};
use project::Project;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
};

pub const SIZE: [u32; 2] = [1280, 720];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub oval: bool,
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub color: [u8; 3],
    pub radius: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Design {
    pub layers: Vec<Element>,
    pub delta: [f32; 2],
    pub smooth: bool,
    pub frames: u32,
}
impl Default for Design {
    fn default() -> Self {
        Self {
            layers: vec![
                Element {
                    oval: false,
                    center: [640., 360.],
                    size: [360., 360.],
                    color: [29, 41, 70],
                    radius: 92.,
                },
                Element {
                    oval: true,
                    center: [607., 363.],
                    size: [214., 214.],
                    color: [149, 185, 255],
                    radius: 0.,
                },
                Element {
                    oval: true,
                    center: [674., 363.],
                    size: [156., 156.],
                    color: [252, 174, 99],
                    radius: 0.,
                },
                Element {
                    oval: true,
                    center: [740., 254.],
                    size: [49., 49.],
                    color: [247, 243, 225],
                    radius: 0.,
                },
            ],
            delta: [0., 0.],
            smooth: true,
            frames: 48,
        }
    }
}
fn kind(app: App) -> (&'static str, &'static str) {
    if app == App::Vector {
        ("vector", "Artwork.vectorcraft")
    } else {
        ("animation", "Scene.anicraft")
    }
}
impl Design {
    pub fn scene() -> Self {
        let mut draft = Self::default();
        for layer in &mut draft.layers {
            layer.center[0] -= 325.;
        }
        draft.delta = [650., 0.];
        draft
    }
    pub fn valid(&self) -> bool {
        (1..=64).contains(&self.layers.len())
            && (2..=240).contains(&self.frames)
            && self.delta.iter().all(|v| v.abs() <= 2500.)
            && self.layers.iter().all(|l| {
                l.center.iter().all(|v| v.abs() <= 2500.)
                    && l.size.iter().all(|v| (1. ..=2500.).contains(v))
                    && (0. ..=720.).contains(&l.radius)
            })
    }
    pub fn latest(project: &Project, app: App) -> Option<(Self, PathBuf)> {
        let (dir, doc) = kind(app);
        let base = Path::new("craft").join(dir);
        let saved: PathBuf = serde_json::from_slice(
            &fs::read(project.scoped(&base.join("latest.json")).ok()?).ok()?,
        )
        .ok()?;
        if !saved.starts_with(&base) || saved.components().count() != 3 {
            return None;
        }
        let path = project.scoped(&saved.join(doc)).ok()?;
        let data: Self = serde_json::from_slice(
            &fs::read(project.scoped(&saved.join("design.json")).ok()?).ok()?,
        )
        .ok()?;
        (data.valid() && path.is_file()).then_some((data, path))
    }
    pub fn save(&self, project: &Project, app: App, queue: &Queue) -> Result<PathBuf> {
        ensure!(
            matches!(app, App::Vector | App::Animation) && self.valid(),
            "Check the artboard and try again."
        );
        let (dir, doc) = kind(app);
        let base = project.scoped(&Path::new("craft").join(dir))?;
        fs::create_dir_all(&base)?;
        let version = tempfile::Builder::new().prefix("edit-").tempdir_in(&base)?;
        let folder = version.path();
        let document = folder.join(doc);
        let mut session = Session::headless(app, &project.root)?;
        let mut run = |op| queue.command(&mut session, op);
        queue.event(app.id(), "Drawing the layers", 0.1);
        run(Intent::Canvas {
            width: SIZE[0],
            height: SIZE[1],
        })?;
        for item in &self.layers {
            let [r, g, b] = item.color;
            let [w, h] = item.size.map(f64::from);
            let [x, y] = item.center.map(f64::from);
            let fill = format!("#{r:02X}{g:02X}{b:02X}");
            queue.command(
                &mut session,
                Intent::Shape {
                    oval: item.oval,
                    bounds: [x - w / 2., y - h / 2., w, h],
                    radius: (item.radius as f64).min(w * 0.5).min(h * 0.5),
                    fill: &fill,
                },
            )?;
        }
        if app == App::Animation {
            let last = self.frames - 1;
            for intent in [
                Intent::AnimationKey(last),
                Intent::GoToFrame(last),
                Intent::SelectAll,
                Intent::Translate(self.delta[0] as f64, self.delta[1] as f64),
                Intent::Tween {
                    smooth: self.smooth,
                },
                Intent::GoToFrame(0),
            ] {
                queue.command(&mut session, intent)?;
            }
        }
        queue.command(&mut session, Intent::Save(&document))?;
        drop(session);
        let mut session = Session::headless(app, &project.root)?;
        queue.command(&mut session, Intent::Open(&document))?;
        queue.command(&mut session, Intent::Inspect)?;
        queue.event(app.id(), "Rendering artwork", 0.4);
        if app == App::Vector {
            queue.command(&mut session, Intent::Artwork(&folder.join("Artwork.svg")))?;
            queue.command(
                &mut session,
                Intent::ArtworkPng(&folder.join("Artwork.png")),
            )?;
        } else {
            queue.command(
                &mut session,
                Intent::DrawFrame {
                    frame: 0,
                    path: &folder.join("Poster.png"),
                },
            )?;
            let scratch = tempfile::tempdir_in(folder)?;
            let frames = scratch.path().join("frames");
            queue.command(&mut session, Intent::DrawFrames(&frames))?;
            queue.event(app.id(), "Encoding the scene", 0.8);
            encode(&frames, &folder.join("Scene.mp4"), self.frames, queue)?;
        }
        queue.control.check()?;
        project::save_json(&folder.join("design.json"), self)?;
        let rel = folder.strip_prefix(&project.root)?.to_owned();
        let _ = version.keep();
        project::save_json(
            &project.scoped(&Path::new("craft").join(dir).join("latest.json"))?,
            &rel,
        )?;
        record_outputs(project)?;
        project.record(
            "user",
            "save_artwork",
            serde_json::json!({"editor":app,"folder":rel}),
        )?;
        Ok(document)
    }
}
fn encode(frames: &Path, target: &Path, count: u32, queue: &Queue) -> Result<()> {
    let mut images = fs::read_dir(frames)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|f| f.extension().is_some_and(|s| s == "png"))
        .collect::<Vec<_>>();
    images.sort();
    ensure!(
        images.len() == count as usize,
        "The scene render is incomplete."
    );
    let mut encoder = project::ffmpeg()
        .args([
            "-nostdin",
            "-v",
            "error",
            "-framerate",
            "24",
            "-f",
            "image2pipe",
            "-c:v",
            "png",
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-crf",
            "15",
            "-pix_fmt",
            "yuv420p",
            "-threads",
            "2",
            "-movflags",
            "+faststart",
        ])
        .arg(target)
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = (|| -> Result<()> {
        let mut input = encoder
            .stdin
            .take()
            .context("No movie encoder available.")?;
        for file in images {
            queue.control.check()?;
            std::io::copy(&mut fs::File::open(file)?, &mut input)?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = encoder.kill();
    }
    let status = encoder.wait()?;
    result?;
    ensure!(status.success(), "The scene could not be encoded.");
    Ok(())
}

#[test]
fn only_finite_bounded_designs_can_be_saved() {
    let mut design = Design::scene();
    assert!(design.valid());
    design.layers[0].size[0] = f32::NAN;
    assert!(!design.valid());
    design.layers.clear();
    assert!(!design.valid());
}
