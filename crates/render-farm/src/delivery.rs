use crate::{Queue, film, graphics, mix, record_outputs};
use anyhow::{Result, ensure};
use media_brain::Library;
use planner::EditPlan;
use project::{Project, save_json};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Output {
    pub id: String,
    pub preview: bool,
    pub movie: PathBuf,
    pub film: PathBuf,
    pub srt: PathBuf,
    pub plan: PathBuf,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaPack {
    pub previews: Vec<Output>,
    pub masters: Vec<Output>,
    pub thumbnails: Vec<PathBuf>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub project: PathBuf,
    pub agent: String,
    pub versions: usize,
    pub pack: MediaPack,
}
pub fn render_one(
    project: &Project,
    library: &Library,
    plan: &EditPlan,
    preview: bool,
    queue: &Queue,
) -> Result<Output> {
    plan.validate(library)?;
    let suffix = if preview { "previews" } else { "final" };
    let dst = PathBuf::from("renders").join(suffix);
    let id = &plan.id;
    let output = Output {
        id: id.clone(),
        preview,
        movie: dst.join(format!("{id}.mp4")),
        film: PathBuf::from(format!(
            "craft/film/{id}{}.fcproj",
            if preview { "-preview" } else { "" }
        )),
        srt: dst.join(format!("{id}.srt")),
        plan: PathBuf::from(format!("plans/{id}.json")),
    };
    queue.event(id, "Mixing sound", 0.05);
    let bed = mix::build(project, library, plan, queue)?;
    queue.event(id, "Animating graphics", 0.15);
    let layers = graphics::build(project, plan, preview, queue)?;
    queue.event(id, "Editing picture and captions", 0.45);
    film::build(
        project,
        library,
        plan,
        &output,
        &layers,
        bed.as_ref(),
        queue,
    )?;
    queue.event(
        id,
        if preview {
            "Preview ready"
        } else {
            "Movie ready"
        },
        1.,
    );
    Ok(output)
}
pub fn previews(
    project: &Project,
    library: &Library,
    plans: &[EditPlan],
    queue: &Queue,
) -> Result<Vec<Output>> {
    ensure!(!plans.is_empty(), "Choose a storyboard before rendering.");
    let outputs = queue.run(plans, |p| render_one(project, library, p, true, queue))?;
    save_json(&project.root.join("renders/previews/index.json"), &outputs)?;
    record_outputs(project)?;
    Ok(outputs)
}
pub fn export(
    project: &Project,
    library: &Library,
    plans: &[EditPlan],
    low: Vec<Output>,
    queue: &Queue,
) -> Result<Report> {
    ensure!(
        !plans.is_empty()
            && plans.iter().all(|p| low
                .iter()
                .any(|o| o.id == p.id && o.preview && project.root.join(&o.movie).is_file())),
        "Finish the previews before exporting."
    );
    let masters = queue.run(plans, |p| render_one(project, library, p, false, queue))?;
    let covers = thumbnails(project, plans, &masters, queue)?;
    let report = Report {
        project: PathBuf::from(project.root.file_name().unwrap()),
        agent: project.settings.agent.clone(),
        versions: plans.len(),
        pack: MediaPack {
            previews: low,
            masters,
            thumbnails: covers,
        },
    };
    record_outputs(project)?;
    save_json(&project.root.join("report.json"), &report)?;
    Ok(report)
}
pub fn thumbnails(
    project: &Project,
    plans: &[EditPlan],
    outputs: &[Output],
    queue: &Queue,
) -> Result<Vec<PathBuf>> {
    let dir = project.root.join("craft/photo");
    fs::create_dir_all(&dir)?;
    (0..3)
        .map(|i| {
            crate::photo::cover(
                project,
                &plans[i % plans.len()],
                &outputs[i % outputs.len()],
                i,
                queue,
            )
        })
        .collect()
}
