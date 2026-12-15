//! Tie each batch of storyboards to the inputs used to make it. Partial
//! agent writes and changed scripts cannot acquire approval after a restart.
use crate::Brief;
use anyhow::Result;
use media_brain::Library;
use project::{Project, save_json};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Serialize, Deserialize)]
pub struct Inputs {
    brief: Brief,
    script: Option<String>,
    sources: BTreeMap<String, String>,
}

const FILE: &str = "plans/inputs.json";

fn script(p: &Project) -> Result<Option<String>> {
    let path = p.scoped(Path::new("media/script.md"))?;
    path.is_file().then(|| media_brain::hash(&path)).transpose()
}

impl Inputs {
    /// Invalidate before writing a new brief, editing a script, or starting
    /// a series of writes. Previous files stay on disk for recovery.
    pub fn invalidate(p: &Project) -> Result<()> {
        save_json(&p.scoped(Path::new(FILE))?, &None::<Inputs>)
    }

    pub fn capture(p: &Project, library: &Library) -> Result<Self> {
        Ok(Self {
            brief: Brief::load(p)?,
            script: script(p)?,
            sources: library
                .media
                .iter()
                .map(|m| (m.id.clone(), m.sha256.clone()))
                .collect(),
        })
    }

    pub fn save(&self, p: &Project) -> Result<()> {
        save_json(&p.scoped(Path::new(FILE))?, self)
    }

    pub fn current(p: &Project, library: &Library) -> Result<bool> {
        let path = p.scoped(Path::new(FILE))?;
        // Standalone storyboards made before this manifest was introduced
        // still require the per-render plan and brand equality checks.
        if !path.exists() {
            return Ok(true);
        }
        let Some(inputs) = serde_json::from_slice::<Option<Self>>(&fs::read(path)?)? else {
            return Ok(false);
        };
        Ok(inputs.brief.same_story(&Brief::load(p)?)
            && inputs.script == script(p)?
            && inputs
                .sources
                .iter()
                .all(|(id, sha)| library.by_id(id).is_some_and(|m| &m.sha256 == sha)))
    }
}

#[test]
fn old_plans_cannot_be_approved_by_reopening_a_different_story() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let project = Project::create(folder.path(), Default::default())?;
    let lib = Library::default();
    let script = project.root.join("media/script.md");
    fs::write(&script, "First line")?;
    Inputs::invalidate(&project)?;
    assert!(!Inputs::current(&project, &lib)?);
    let mut brief = Brief::default();
    brief.save(&project)?;
    let selected = Inputs::capture(&project, &lib)?;
    selected.save(&project)?;
    assert!(Inputs::current(&project, &lib)?);
    brief.full_pack = true;
    brief.save(&project)?;
    assert!(Inputs::current(&project, &lib)?);
    fs::write(&script, "A new line")?;
    assert!(!Inputs::current(&project, &lib)?);
    fs::write(&script, "First line")?;
    brief.title = "A new episode".into();
    brief.save(&project)?;
    assert!(!Inputs::current(&project, &lib)?);
    Inputs::invalidate(&project)?;
    Brief::default().save(&project)?;
    assert!(!Inputs::current(&project, &lib)?);
    Ok(())
}
