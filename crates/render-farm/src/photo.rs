use crate::{Output, Queue, frame};
use anyhow::{Context, Result};
use craft_adapter::{App, Intent::*, Session};
use planner::{BrandKit, Brief, EditPlan, Track};
use project::Project;
use std::path::{Path, PathBuf};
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
pub(crate) fn cover(
    project: &Project,
    plan: &EditPlan,
    output: &Output,
    i: usize,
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
    let at = candidates
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(target, |(_, at)| at);
    let path = PathBuf::from(format!("renders/final/thumbnail-{}.png", i + 1));
    let doc = project
        .root
        .join(format!("craft/photo/cover-{}.psd", i + 1));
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
    let cues = plan.cues();
    let text = cues
        .get(if i == 2 { 1 } else { 0 })
        .or_else(|| cues.first())
        .map(|c| c.text.as_str())
        .unwrap_or(&project.settings.name);
    let headline = text
        .trim_end_matches('.')
        .chars()
        .take(48)
        .collect::<String>();
    let size = (2020. / headline.chars().count().max(1) as f64).min(100.);
    queue.command(
        &mut photo,
        Brand {
            text: &headline,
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
