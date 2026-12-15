use crate::Queue;
use anyhow::{Result, ensure};
use media_brain::{Index, Library, Options};
use project::{Project, Settings, save_json};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Reserve a brand-new project for every run. Existing edits stay intact, even
/// on retry after cancellation. Only the batch report points to the latest run.
pub fn stage(input: &Path, out: &Path, agent: &str, queue: &Queue) -> Result<Project> {
    let input = input.canonicalize()?;
    let sources = media_brain::sources(&input)?;
    ensure!(
        !sources.is_empty(),
        "No supported footage was found. Add local videos or photos."
    );
    fs::create_dir_all(out)?;
    let out = out.canonicalize()?;
    ensure!(
        !out.starts_with(&input),
        "Choose an export folder outside the footage folder."
    );
    let name = input
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let mut n = 1;
    let dir = loop {
        let dir = out.join(if n == 1 {
            format!("{name}.cutroom")
        } else {
            format!("{name}-{n}.cutroom")
        });
        match fs::create_dir(&dir) {
            Ok(()) => break dir,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e.into()),
        }
    };
    let project = Project::create(
        dir,
        Settings {
            name,
            agent: agent.into(),
            ..Default::default()
        },
    )?;
    let media = project.root.join("media");
    let mut provenance = vec![];
    let licenses = fs::read(input.join("assets.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
        .unwrap_or_default();
    for file in &sources {
        queue.control.check()?;
        let relative = file.strip_prefix(&input)?;
        let dest = media.join(relative);
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::copy(file, &dest)?;
        for ext in ["srt", "vtt", "SRT", "VTT"] {
            let side = file.with_extension(ext);
            if side.is_file() {
                fs::copy(&side, dest.with_extension(ext))?;
                break;
            }
        }
        let mut info = licenses
            .iter()
            .find(|l| l["path"] == relative.to_string_lossy().as_ref())
            .cloned()
            .unwrap_or_else(
                || json!({"source":"Local import","license":"User supplied, rights unverified"}),
            );
        info["path"] = json!(Path::new("media").join(relative));
        provenance.push(info);
    }
    if input.join("script.md").is_file() {
        fs::copy(input.join("script.md"), media.join("script.md"))?;
    }
    save_json(&project.root.join("assets.json"), &provenance)?;
    Ok(project)
}
pub fn import(input: &Path, out: &Path, agent: &str, queue: &Queue) -> Result<(Project, Library)> {
    let project = stage(input, out, agent, queue)?;
    let lib = Index::open(&project.root)?.scan(
        &project.root.join("media"),
        &Options::default(),
        |p| {
            queue.event(&p.name, "Indexing footage", p.done as f32 / p.total as f32);
        },
    )?;
    queue.control.check()?;
    Ok((project, lib))
}

pub fn record_outputs(project: &Project) -> Result<()> {
    let path = project.root.join("assets.json");
    let mut assets: Vec<Value> = serde_json::from_slice(&fs::read(&path)?)?;
    let mut files = Vec::new();
    fn collect(folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
        for file in fs::read_dir(folder)? {
            let file = file?;
            if file.file_type()?.is_dir() {
                collect(&file.path(), files)?;
            } else if file.file_type()?.is_file() {
                files.push(file.path());
            }
        }
        Ok(())
    }
    for f in ["craft", "renders"] {
        collect(&project.root.join(f), &mut files)?;
    }
    files.sort();
    for file in files {
        let relative = file.strip_prefix(&project.root)?;
        if assets.iter().any(|a| a["path"] == json!(relative)) {
            continue;
        }
        let (source, license) = if relative.starts_with("craft/sound/tones") {
            ("Original procedural synthesis", "CC0-1.0")
        } else {
            (
                match relative
                    .components()
                    .nth(1)
                    .and_then(|s| s.as_os_str().to_str())
                {
                    Some("motion") => "Editable motion graphics from the script",
                    Some("photo") => "Thumbnail from an edited frame",
                    Some("sound") => "Mix of project audio and original effects",
                    _ => "Edit derived from the project media",
                },
                "Inherits the rights of its source assets",
            )
        };
        assets.push(json!({"path":relative,"source":source,"license":license}));
    }
    save_json(&path, &assets)
}
