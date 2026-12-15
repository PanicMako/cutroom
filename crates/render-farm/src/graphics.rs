use crate::Queue;
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Intent::*, Session, Transform as T};
use planner::{EditPlan, GraphicKind};
use project::Project;
use std::{fs, path::PathBuf};

pub(crate) struct Layer {
    pub path: PathBuf,
    pub at: f64,
    pub duration: f64,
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
            let signature = serde_json::to_vec(&(g, plan.target.fps))?;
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
            let size = (w * 0.038)
                .min(w * 1.32 / g.text.chars().count().max(1) as f64)
                .max(w * 0.019);
            let bar =
                (size * (0.62 * g.text.chars().count() as f64 + 2.)).clamp(w * 0.28, w * 0.92);
            let x = if g.kind == GraphicKind::LowerThird {
                w * 0.05 + bar * 0.5
            } else {
                w * 0.5
            };
            let color = if matches!(
                g.kind,
                GraphicKind::LogoSting | GraphicKind::MissingShotCard
            ) {
                "#ffce52"
            } else {
                "#ffffff"
            };
            if fullscreen {
                queue.command(&mut session, Background("#10243b"))?;
            } else {
                queue.command(
                    &mut session,
                    Rectangle {
                        center: [x, y],
                        size: [bar, size * 2.],
                        color: "#10243b",
                    },
                )?;
            }
            let mark = queue.command(
                &mut session,
                Rectangle {
                    center: [x, y + size],
                    size: [bar * 0.22, size * 0.1],
                    color: "#ffce52",
                },
            )?["layer"]
                .as_u64()
                .context("Rebuild the graphic accent.")?;
            let title = queue.command(
                &mut session,
                Title {
                    text: &g.text,
                    x,
                    y: y + size * 0.35,
                    size,
                    color,
                },
            )?["layer"]
                .as_u64()
                .context("Rebuild the title layer.")?;
            for (layer, start) in [(title, 93.), (mark, 5.)] {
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
        }
    }
    Ok(layers)
}
