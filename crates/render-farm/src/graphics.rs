use crate::Queue;
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Intent::*, Session, Transform as T};
use planner::{Brief, EditPlan, GraphicKind};
use project::Project;
use std::{fs, path::PathBuf};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) struct Layer {
    pub path: PathBuf,
    pub at: f64,
    pub duration: f64,
}

fn lines(text: &str, limit: usize) -> Vec<String> {
    // A short title only has a few possible line breaks. Minimize the
    // number of rows first, then the squared unused space on every row.
    let mut words = vec![];
    for word in text.split_whitespace() {
        let mut start = 0;
        let mut width = 0;
        for (index, cluster) in word.grapheme_indices(true) {
            let len = cluster.chars().count();
            if width > 0 && width + len > limit {
                words.push((&word[start..index], width));
                start = index;
                width = 0;
            }
            width += len;
        }
        words.push((&word[start..], width));
    }
    let mut costs = vec![(0, 0, 0); words.len() + 1];
    for i in (0..words.len()).rev() {
        let mut best = (usize::MAX, usize::MAX, 0);
        let mut width = 0;
        for j in i..words.len() {
            width += words[j].1 + usize::from(j != i);
            if j > i && width > limit {
                break;
            }
            let (count, penalty, _) = costs[j + 1];
            best = best.min((
                count + 1,
                penalty + limit.saturating_sub(width).pow(2),
                j + 1,
            ));
        }
        costs[i] = best;
    }
    let mut rows = vec![];
    let mut i = 0;
    while i < words.len() {
        let end = costs[i].2;
        rows.push(
            words[i..end]
                .iter()
                .map(|w| w.0)
                .collect::<Vec<_>>()
                .join(" "),
        );
        i = end;
    }
    rows
}

#[test]
fn motion_titles_balance_rows_without_splitting_clusters() {
    assert_eq!(lines("Cut a scene in two", 14), ["Cut a scene", "in two"]);
    assert_eq!(lines("एकीकृत", 2).concat(), "एकीकृत");
    assert!(lines("किकिकि", 3).iter().all(|row| row == "कि"));
    assert_eq!(lines("👩🏽‍💻", 2), ["👩🏽‍💻"]);
}

/// Each graphic lives in its own, independently editable composition. The
/// transparent picture is laid above the cut, with separate text and panel.
pub(crate) fn build(
    project: &Project,
    plan: &EditPlan,
    preview: bool,
    queue: &Queue,
) -> Result<Vec<Layer>> {
    let (width, height) = plan.target.aspect.dimensions(preview);
    let brief = Brief::load(project)?;
    let kit = brief.look();
    let (w, h) = (width as f64, height as f64);
    let dir = project
        .root
        .join("craft/motion")
        .join(&plan.id)
        .join(format!("{width}x{height}"));
    fs::create_dir_all(&dir)?;
    let mut layers = vec![];
    for (at, b) in plan.timeline() {
        for g in &b.motion_graphics {
            let stem = dir.join(format!("{:02}-{:?}", layers.len() + 1, g.kind));
            let path = stem.with_extension("mov");
            let comp = stem.with_extension("ecproj");
            let stamp = stem.with_extension("json");
            layers.push(Layer {
                path: path.clone(),
                at: at + g.at_s,
                duration: g.duration_s,
            });
            let signature = serde_json::to_vec(&(3, g, plan.target.fps, kit))?;
            if comp.is_file()
                && path.is_file()
                && fs::read(&stamp).ok().as_ref() == Some(&signature)
            {
                continue;
            }
            let mut session = Session::headless(App::Motion, &project.root)?;
            queue.command(&mut session, New("Graphic"))?;
            queue.command(
                &mut session,
                Comp {
                    name: "Main",
                    width,
                    height,
                    fps: plan.target.fps,
                    duration: g.duration_s,
                },
            )?;
            let fullscreen = g.kind == GraphicKind::MissingShotCard;
            let y = h * match g.kind {
                GraphicKind::LowerThird => 0.68,
                GraphicKind::Callout => 0.32,
                GraphicKind::MissingShotCard => 0.5,
                GraphicKind::LogoSting => 0.7,
                _ => 0.155,
            };
            let rows = lines(&g.text, if width < height { 20 } else { 36 });
            let longest = rows.iter().map(|s| s.chars().count()).max().unwrap_or(1) as f64;
            let height_limit = if fullscreen { 0.65 } else { 0.24 };
            let line_box = 2. + (rows.len() - 1) as f64 * 1.18;
            let size = (w * if width < height { 0.067 } else { 0.038 })
                .min(w * 1.32 / longest)
                .min(h * height_limit / line_box);
            let bar = (size * (0.62 * longest + 2.)).clamp(w * 0.28, w * 0.91);
            let block = size * line_box;
            let x = if g.kind == GraphicKind::LowerThird {
                w * 0.05 + bar * 0.5
            } else {
                w * 0.5
            };
            let color = if matches!(
                g.kind,
                GraphicKind::LogoSting | GraphicKind::MissingShotCard
            ) {
                &kit.accent
            } else {
                &kit.foreground
            };
            if fullscreen {
                queue.command(&mut session, Background(&kit.background))?;
            } else {
                queue.command(
                    &mut session,
                    Rectangle {
                        center: [x, y],
                        size: [bar, block],
                        color: &kit.background,
                    },
                )?;
            }
            let mark = queue.command(
                &mut session,
                Rectangle {
                    center: [x, y + block * 0.5],
                    size: [bar * 0.22, size * 0.1],
                    color: &kit.accent,
                },
            )?["layer"]
                .as_u64()
                .context("Rebuild the graphic accent.")?;
            let mut animations = vec![(mark, 5.)];
            for (n, row) in rows.iter().enumerate() {
                let title = queue.command(
                    &mut session,
                    Title {
                        text: row,
                        font: &kit.font,
                        x,
                        y: y + size * (0.35 + (n as f64 - (rows.len() - 1) as f64 * 0.5) * 1.18),
                        size,
                        color,
                    },
                )?["layer"]
                    .as_u64()
                    .context("Rebuild the title layer.")?;
                animations.push((title, 93.));
            }
            for (layer, start) in animations {
                for (time, scale) in [(0., start), (0.22_f64.min(g.duration_s * 0.6), 100.)] {
                    queue.command(
                        &mut session,
                        Keyframe {
                            layer,
                            at: time,
                            value: T::Scale(scale),
                        },
                    )?;
                }
            }
            let backup = crate::publish::Batch::rebuild(project, &[&comp, &path, &stamp])?;
            queue.command(&mut session, Save(&comp))?;
            queue.command(
                &mut session,
                Enqueue {
                    comp: "Main",
                    path: &path,
                    alpha: true,
                },
            )?;
            queue.command(&mut session, Render)?;
            ensure!(
                path.is_file(),
                "Motion did not finish. Check the render queue and retry."
            );
            project::atomic_write(&stamp, &signature)?;
            crate::publish::Batch::finish_rebuild(backup, &plan.id)?;
        }
    }
    Ok(layers)
}
