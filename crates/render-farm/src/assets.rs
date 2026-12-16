use crate::Queue;
use anyhow::{Result, ensure};
use media_brain::{Index, Library, Speech};
use project::{Project, Settings, save_json};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Reserve a brand-new project for every run. Existing edits stay intact, even
/// on retry after cancellation. Only the batch report points to the latest run.
pub fn stage(input: &Path, out: &Path, agent: &str, queue: &Queue) -> Result<Project> {
    ensure!(
        !media_brain::reference_path(input),
        "Use the Style Library for reference footage."
    );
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
            if side.is_file() && media_brain::can_import(&side) {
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
    if input.join("script.md").is_file() && media_brain::can_import(&input.join("script.md")) {
        fs::copy(input.join("script.md"), media.join("script.md"))?;
    }
    save_json(&project.root.join("assets.json"), &provenance)?;
    Ok(project)
}
pub fn import(input: &Path, out: &Path, agent: &str, queue: &Queue) -> Result<(Project, Library)> {
    import_with_speech(input, out, agent, queue, Speech::default())
}
pub fn import_with_speech(
    input: &Path,
    out: &Path,
    agent: &str,
    queue: &Queue,
    speech: Speech,
) -> Result<(Project, Library)> {
    let project = stage(input, out, agent, queue)?;
    speech.save(&project)?;
    let lib =
        Index::open(&project.root)?.scan(&project.root.join("media"), &speech.options(), |p| {
            queue.event(&p.name, "Indexing footage", p.done as f32 / p.total as f32);
        })?;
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
            } else if file.file_type()?.is_file()
                && !file.path().extension().is_some_and(|s| s == "lock")
            {
                files.push(file.path());
            }
        }
        Ok(())
    }
    for f in ["craft", "renders"] {
        collect(&project.root.join(f), &mut files)?;
    }
    files.sort();
    // A newly caption-free export may have retired its old sidecars, and
    // rebuilt sessions can move under revisions. Reconcile generated paths
    // only. Keep rights records for original media even if a drive goes offline.
    assets.retain(|a| {
        let Some(file) = a["path"].as_str().map(Path::new) else {
            return true;
        };
        !(file.starts_with("craft") || file.starts_with("renders"))
            || files.binary_search(&project.root.join(file)).is_ok()
    });
    let known = assets
        .iter()
        .filter_map(|a| a["path"].as_str().map(PathBuf::from))
        .collect::<std::collections::HashSet<_>>();
    for file in files {
        let relative = file.strip_prefix(&project.root)?;
        if known.contains(relative) {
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
                    Some("screen") => {
                        "Smoothed pointer and typing timing from the original recording"
                    }
                    Some("photo") => "Thumbnail from an edited frame",
                    Some("vector") => "Original vector layers drawn in the project",
                    Some("animation") => "Original artwork animated with keyframes in the project",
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

#[test]
fn reference_roots_and_aliases_cannot_become_edit_media() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let base = temp.path().canonicalize()?;
    let shoot = base.join("shoot");
    let out = base.join("edits");
    let reference = shoot.join("Style-Refs").join("shorts");
    fs::create_dir_all(&reference)?;
    fs::write(reference.join("example.mov"), "reference")?;
    fs::write(reference.join("example.srt"), "reference captions")?;
    assert_eq!(media_brain::reference_sources(&reference)?.len(), 1);
    assert!(stage(&reference, &out, "rules", &Queue::default()).is_err());
    assert!(!out.exists());
    fs::write(shoot.join("original.mov"), "original")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(reference.join("example.mov"), shoot.join("linked.mov"))?;
        symlink(reference.join("example.srt"), shoot.join("original.srt"))?;
        symlink(&reference, base.join("alias"))?;
        assert!(stage(&base.join("alias"), &out, "rules", &Queue::default()).is_err());
    }
    let project = stage(&shoot, &out, "rules", &Queue::default())?;
    let media = project.root.join("media");
    assert_eq!(fs::read_dir(&media)?.count(), 1);
    assert_eq!(fs::read(media.join("original.mov"))?, b"original");
    Ok(())
}

#[test]
fn only_retired_generated_assets_are_removed_from_the_index() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), Default::default())?;
    let assets = project.root.join("assets.json");
    let record = json!({"path":"media/temporarily-offline.mp4","license":"Original license"});
    save_json(&assets, &json!([record,{"path":"renders/final/old.srt"}]))?;
    fs::write(project.root.join("renders/final/today.mp4"), b"today")?;
    record_outputs(&project)?;
    record_outputs(&project)?;
    let list: Vec<Value> = serde_json::from_slice(&fs::read(assets)?)?;
    assert_eq!(list.len(), 2);
    assert_eq!(list[0], record);
    assert_eq!(
        list[1]["path"],
        json!(Path::new("renders").join("final").join("today.mp4"))
    );
    Ok(())
}
