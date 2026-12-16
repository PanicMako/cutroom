use crate::{Output, Queue, frame};
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Intent::*, Session};
use planner::{BrandKit, Brief, EditPlan, Track};
use project::Project;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tiny_skia::{Paint, Pixmap, Rect, Transform as Matrix};

fn rgb(value: &str) -> (u8, u8, u8) {
    let n = u32::from_str_radix(value.trim_start_matches('#'), 16).unwrap_or_default();
    ((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
fn background(path: &Path, i: usize, kit: &BrandKit) -> Result<()> {
    let mut image = Pixmap::new(1280, 720)
        .context("Cannot allocate the cover image. Close an unused project and retry.")?;
    let mut ink = Paint::default();
    let (r, g, b) = if kit == &BrandKit::default() {
        [(13, 31, 53), (17, 59, 50), (34, 29, 59)][i]
    } else {
        rgb(&kit.background)
    };
    for y in 340..720 {
        let t = ((y - 340) as f32 / 220.).min(1.);
        let a = (255. * t * t * (3. - 2. * t)).round() as u8;
        ink.set_color_rgba8(r, g, b, a);
        image.fill_rect(
            Rect::from_xywh(0., y as f32, 1280., 1.).unwrap(),
            &ink,
            Matrix::identity(),
            None,
        );
    }
    let (r, g, b) = if kit == &BrandKit::default() {
        [(255, 207, 76), (165, 236, 196), (184, 167, 253)][i]
    } else {
        rgb(&kit.accent)
    };
    ink.set_color_rgba8(r, g, b, 255);
    image.fill_rect(
        Rect::from_xywh(64., 532., 88., 10.).unwrap(),
        &ink,
        Matrix::identity(),
        None,
    );
    image.save_png(path)?;
    Ok(())
}
/// Save the user's exact frame and headline separately from generated art.
/// The full export can reproduce a choice made on a low-resolution preview.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoverChoice {
    pub plan: EditPlan,
    pub at: f64,
    pub headline: String,
}

/// Captions may be grouped into short runs for fast reading. The cover
/// needs the full idea, even when the first cue only has two or three words.
pub fn cover_headline(plan: &EditPlan, slot: usize, fallback: &str) -> String {
    let mut phrases = plan
        .beats
        .iter()
        .filter(|b| b.captions && !b.cues.is_empty());
    let first = phrases.next();
    let beat = if slot == 2 {
        phrases.next().or(first)
    } else {
        first
    };
    let mut title = String::new();
    if let Some(beat) = beat {
        for cue in &beat.cues {
            if !title.is_empty() {
                title.push(' ');
            }
            title.push_str(cue.text.trim());
            if title.ends_with(['.', '!', '?', '।', '॥', '؟', '。', '！', '？']) {
                break;
            }
        }
    }
    let text = if title.is_empty() { fallback } else { &title };
    let prefix = planner::bounded_text(text, 48);
    if prefix.len() < text.len()
        && !text[prefix.len()..].starts_with(char::is_whitespace)
        && let Some((phrase, _)) = prefix.rsplit_once(char::is_whitespace)
        && !phrase.trim().is_empty()
    {
        return phrase.trim().to_owned();
    }
    prefix.trim().to_owned()
}

fn headline_size(text: &str) -> f64 {
    // Reserve the two side margins. Wide uppercase words need considerably
    // more room than the same caption in sentence case.
    let ems = text
        .chars()
        .map(|c| match c {
            'W' | 'M' | 'w' | '@' | 'm' => 1.03,
            'I' | 'i' | 'l' | '!' | '.' | ',' | ' ' => 0.32,
            c if c.is_ascii_uppercase() => 0.75,
            c if c.is_ascii() => 0.59,
            '\u{0900}'..='\u{0dff}' => 0.63,
            _ => 1.0,
        })
        .sum::<f64>();
    (1100. / ems.max(1.)).min(100.)
}
impl CoverChoice {
    fn path(index: usize) -> PathBuf {
        PathBuf::from(format!("craft/photo/choice-{}.json", index + 1))
    }
    pub fn load(project: &Project, index: usize) -> Option<Self> {
        let path = project.scoped(&Self::path(index)).ok()?;
        let choice: Self = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        choice.valid().then_some(choice)
    }
    fn valid(&self) -> bool {
        (0. ..self.plan.duration()).contains(&self.at)
            && !self.headline.trim().is_empty()
            && !self.headline.contains(['\n', '\r'])
            && self.headline.chars().count() <= 48
    }
    pub fn save(
        &self,
        project: &Project,
        i: usize,
        preview: bool,
        queue: &Queue,
    ) -> Result<PathBuf> {
        ensure!(
            i < 3 && self.valid(),
            "Select a cover frame and enter a short headline."
        );
        ensure!(
            App::Photo.cli().is_file(),
            "Install Photo to make an editable cover."
        );
        let outputs: Vec<Output> = if preview {
            serde_json::from_slice(&fs::read(
                project.scoped(Path::new("renders/previews/index.json"))?,
            )?)?
        } else {
            serde_json::from_slice::<crate::Report>(&fs::read(
                project.scoped(Path::new("report.json"))?,
            )?)?
            .pack
            .masters
        };
        let output = outputs
            .iter()
            .find(|o| o.preview == preview && crate::current(project, &self.plan, o))
            .context("This cut has changed. Refresh it and try again.")?;
        let folder = project.scoped(Path::new("craft/photo"))?;
        fs::create_dir_all(folder)?;
        let path = cover(project, &self.plan, output, i, Some(self), queue)?;
        project::save_json(&project.scoped(&Self::path(i))?, self)?;
        crate::record_outputs(project)?;
        project.record("user", "choose_cover", serde_json::json!({"id":self.plan.id,"slot":i+1,"at":self.at,"headline":self.headline,"preview":preview}))?;
        Ok(path)
    }
}

pub(crate) fn cover(
    project: &Project,
    plan: &EditPlan,
    output: &Output,
    i: usize,
    choice: Option<&CoverChoice>,
    queue: &Queue,
) -> Result<PathBuf> {
    let brief = Brief::load(project)?;
    let kit = brief.look();
    let target = plan
        .thumbnail_frames_s
        .get(i)
        .copied()
        .unwrap_or_else(|| plan.duration() * (i as f64 + 0.5) / 3.);
    let mut candidates = vec![];
    for (begin, b) in plan.timeline() {
        for c in b.clips.iter().filter(|c| c.picture()) {
            for fraction in [0.43, 0.8, 0.35] {
                let local = c.offset_s + c.duration() * fraction;
                let at = begin + local;
                if b.motion_graphics
                    .iter()
                    .any(|g| local >= g.at_s && local < g.at_s + g.duration_s + 0.05)
                {
                    continue;
                }
                let penalty = if (i == 0) == (c.track == Track::ARoll) {
                    0.
                } else {
                    plan.duration()
                };
                candidates.push(((at - target).abs() + penalty, at));
            }
        }
    }
    let automatic = candidates
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(target, |(_, at)| at);
    let at = choice.map_or(automatic, |c| c.at);
    let folder = if output.preview { "previews" } else { "final" };
    let prefix = if output.preview { "draft" } else { "cover" };
    let path = PathBuf::from(format!("renders/{folder}/thumbnail-{}.png", i + 1));
    let doc = project
        .root
        .join(format!("craft/photo/{prefix}-{}.psd", i + 1));
    let still = doc.with_extension("png");
    let design = doc.with_extension("overlay.png");
    let backup = crate::publish::Batch::rebuild(project, &[&doc, &still, &design, &path])?;
    frame(project, &output.film, at, &still, queue)?;
    if !App::Photo.cli().is_file() || plan.target.aspect != planner::Aspect::Wide {
        // A default installation can still deliver a clean still from Video.
        // Keep the original frame so adding Photo later can produce a PSD.
        let source = Pixmap::load_png(&still)?;
        let mut image = Pixmap::new(1280, 720).context("Close an unused project and retry.")?;
        let scale = (1280. / source.width() as f32).max(720. / source.height() as f32);
        let transform = Matrix::from_scale(scale, scale).post_translate(
            (1280. - source.width() as f32 * scale) * 0.5,
            (720. - source.height() as f32 * scale) * 0.5,
        );
        image.draw_pixmap(
            0,
            0,
            source.as_ref(),
            &tiny_skia::PixmapPaint {
                quality: tiny_skia::FilterQuality::Bicubic,
                ..Default::default()
            },
            transform,
            None,
        );
        if !App::Photo.cli().is_file() {
            image.save_png(project.root.join(&path))?;
            crate::publish::Batch::finish_rebuild(backup, &plan.id)?;
            return Ok(path);
        }
        image.save_png(&still)?;
    }
    background(&design, i, kit)?;
    let mut photo = Session::headless(App::Photo, &project.root)?;
    queue.command(&mut photo, Thumbnail(&still))?;
    queue.command(
        &mut photo,
        ResizePhoto {
            width: 1280,
            height: 720,
        },
    )?;
    queue.command(&mut photo, Logo(&design))?;
    let text = cover_headline(plan, i, &project.settings.name);
    let title = choice.map_or_else(|| text.trim_end_matches('.'), |c| c.headline.trim());
    let headline = planner::bounded_text(title, 48);
    let size = headline_size(headline);
    queue.command(
        &mut photo,
        Brand {
            text: headline,
            font: &kit.font,
            x: 60.,
            y: 650.,
            size,
            color: &kit.foreground,
        },
    )?;
    queue.command(&mut photo, Save(&doc))?;
    queue.command(&mut photo, Png(&project.root.join(&path)))?;
    crate::publish::Batch::finish_rebuild(backup, &plan.id)?;
    Ok(path)
}

#[test]
fn cover_size_allows_room_for_wide_letters() {
    assert!(headline_size("MAKE SPACE FOR DEEP WORK") < 80.);
    assert!(headline_size(&"W".repeat(48)) * 48. <= 1100.);
    assert_eq!(headline_size("First look"), 100.);
}
