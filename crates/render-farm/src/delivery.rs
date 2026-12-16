use crate::publish::Batch;
use crate::{Queue, film, graphics, mix, record_outputs};
use anyhow::{Context, Result, ensure};
use media_brain::Library;
use planner::{Aspect, Brief, EditPlan};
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
    #[serde(default)]
    pub alternate_aspects: Vec<Output>,
    #[serde(default)]
    pub metadata: Vec<PathBuf>,
    #[serde(default)]
    pub full: bool,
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
    render_aspect(project, library, plan, preview, false, queue)
}
fn render_aspect(
    project: &Project,
    library: &Library,
    plan: &EditPlan,
    preview: bool,
    alternate: bool,
    queue: &Queue,
) -> Result<Output> {
    plan.validate(library)?;
    let suffix = if preview { "previews" } else { "final" };
    let mut dst = PathBuf::from("renders").join(suffix);
    let mut film = PathBuf::from("craft/film");
    if alternate {
        dst.push(plan.target.aspect.slug());
        film.push(plan.target.aspect.slug());
    }
    for path in [dst.join("decisions"), film.clone()] {
        fs::create_dir_all(project.scoped(&path)?)?;
    }
    let id = &plan.id;
    let output = Output {
        id: id.clone(),
        preview,
        movie: dst.join(format!("{id}.mp4")),
        film: film.join(format!(
            "{id}{}.fcproj",
            if preview { "-preview" } else { "" }
        )),
        srt: dst.join(format!("{id}.srt")),
        plan: dst.join(format!("decisions/{id}.json")),
    };
    queue.event(id, "Mixing sound", 0.05);
    let bed = mix::build(project, library, plan, queue)?;
    queue.event(id, "Animating graphics", 0.15);
    let layers = graphics::build(project, plan, preview, queue)?;
    let backup = Batch::rebuild(
        project,
        &[
            &output.film,
            &output.film.with_extension("framing.json"),
            &output.movie,
            &output.srt,
            &output.srt.with_extension("vtt"),
            &output.plan,
            &output.plan.with_extension("brand.json"),
        ],
    )?;
    queue.event(id, "Editing picture and captions", 0.45);
    film::build(
        project,
        library,
        plan,
        &output,
        film::Sources {
            graphics: &layers,
            bed: bed.as_ref(),
            narration: None,
        },
        queue,
    )?;
    save_json(&project.root.join(&output.plan), plan)?;
    save_json(
        &project.root.join(&output.plan).with_extension("brand.json"),
        Brief::load(project)?.look(),
    )?;
    Batch::finish_rebuild(backup, id)?;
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
pub fn current(project: &Project, plan: &EditPlan, output: &Output) -> bool {
    let check = || -> Result<bool> {
        if output.id != plan.id
            || !project.scoped(&output.movie)?.is_file()
            || !project.scoped(&output.film)?.is_file()
        {
            return Ok(false);
        }
        let snapshot: EditPlan = serde_json::from_slice(&fs::read(project.scoped(&output.plan)?)?)?;
        let path = project.scoped(&output.plan.with_extension("brand.json"))?;
        let brand = if path.exists() {
            serde_json::from_slice(&fs::read(&path)?)?
        } else {
            planner::BrandKit::default()
        };
        Ok(snapshot == *plan && Brief::load(project)?.look() == &brand)
    };
    check().unwrap_or(false)
}
/// Update one reviewed cut. Keep every unrelated preview and its editor files.
pub fn refresh_preview(
    project: &Project,
    library: &Library,
    plan: &EditPlan,
    queue: &Queue,
) -> Result<Output> {
    ensure!(
        planner::Inputs::current(project, library)?,
        "Refresh the storyboards before reviewing."
    );
    let index = project.scoped(std::path::Path::new("renders/previews/index.json"))?;
    let mut previews: Vec<Output> = serde_json::from_slice(&fs::read(&index)?)?;
    let item = previews
        .iter_mut()
        .find(|o| o.id == plan.id && o.preview)
        .context("Make previews before reviewing a cut.")?;
    let output = render_one(project, library, plan, true, queue)?;
    *item = output.clone();
    save_json(&index, &previews)?;
    record_outputs(project)?;
    project.record(
        "system",
        "refresh_preview",
        serde_json::json!({"id":plan.id}),
    )?;
    Ok(output)
}
pub fn previews(
    project: &Project,
    library: &Library,
    plans: &[EditPlan],
    queue: &Queue,
) -> Result<Vec<Output>> {
    ensure!(!plans.is_empty(), "Choose a storyboard before rendering.");
    ensure!(
        planner::Inputs::current(project, library)?,
        "Plan the storyboards again before rendering."
    );
    let inputs = planner::Inputs::capture(project, library)?;
    let outputs = queue.run(plans, |p| render_one(project, library, p, true, queue))?;
    save_json(&project.root.join("renders/previews/index.json"), &outputs)?;
    inputs.save(project)?;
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
        planner::Inputs::current(project, library)?,
        "Refresh the storyboards before exporting."
    );
    ensure!(
        !plans.is_empty()
            && plans
                .iter()
                .all(|p| low.iter().any(|o| o.preview && current(project, p, o))),
        "One or more edits changed. Refresh their previews before exporting."
    );
    let brief = Brief::load(project)?;
    let masters = queue.run(plans, |p| render_one(project, library, p, false, queue))?;
    let alternate_aspects = if brief.full_pack {
        let versions = queue.run(plans, |plan| {
            [Aspect::Wide, Aspect::Portrait, Aspect::Square]
                .into_iter()
                .filter(|&a| a != plan.target.aspect)
                .map(|aspect| {
                    let mut variant = plan.clone();
                    variant.target.aspect = aspect;
                    queue.event(&plan.id, &format!("Reframing for {}", aspect.slug()), 0.);
                    render_aspect(project, library, &variant, false, true, queue)
                })
                .collect::<Result<Vec<_>>>()
        })?;
        versions.into_iter().flatten().collect()
    } else {
        Vec::new()
    };
    let metadata = plans
        .iter()
        .map(|plan| {
            crate::publishing::Copy::from_plan(project, library, plan, &brief)
                .save(project, &plan.id)
        })
        .collect::<Result<Vec<_>>>()?;
    let covers = thumbnails(project, plans, &masters, queue)?;
    let report = Report {
        project: PathBuf::from(project.root.file_name().unwrap()),
        agent: project.settings.agent.clone(),
        versions: plans.len(),
        pack: MediaPack {
            previews: low,
            masters,
            thumbnails: covers,
            alternate_aspects,
            metadata,
            full: brief.full_pack,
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
            let choice = crate::CoverChoice::load(project, i);
            let selected = choice
                .as_ref()
                .and_then(|c| plans.iter().position(|p| p == &c.plan));
            let index = selected.unwrap_or(i % plans.len());
            crate::photo::cover(
                project,
                &plans[index],
                &outputs[index],
                i,
                choice.as_ref().filter(|_| selected.is_some()),
                queue,
            )
        })
        .collect()
}
