//! Shared project layout, metadata and branding.
mod runtime;
use anyhow::{Result, ensure};
pub use runtime::{demo, ffmpeg, ffprobe, resources, worker_command};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};
#[derive(Deserialize, Debug)]
pub struct Branding {
    pub name: String,
    pub icon: String,
    pub accent: String,
    pub ink: String,
    pub paper: String,
}

pub static BRAND: LazyLock<Branding> = LazyLock::new(|| {
    toml::from_str(include_str!("../../../branding.toml")).expect("check branding.toml")
});

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Default, Clone)]
#[serde(default)]
pub struct Settings {
    pub name: String,
    pub brief: String,
    pub agent: String,
    pub style_cards: Vec<String>,
    pub brand_kit: Option<String>,
}

/// Write next to the destination so even a crash mid-write keeps the last good version.
pub fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    file.write_all(contents)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub fn save_json(path: &Path, value: &impl Serialize) -> Result<()> {
    atomic_write(path, &serde_json::to_vec_pretty(value)?)
}

#[derive(Debug, Clone)]
pub struct Project {
    pub root: PathBuf,
    pub settings: Settings,
}

impl Project {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().canonicalize()?;
        let settings = toml::from_str(&fs::read_to_string(root.join("project.toml"))?)?;
        Ok(Self { root, settings })
    }
    pub fn create(root: impl AsRef<Path>, settings: Settings) -> Result<Self> {
        let path = root.as_ref();
        ensure!(
            !path.exists() || fs::read_dir(path)?.next().is_none(),
            "Choose an empty folder for the new project."
        );
        for sub in [
            "media",
            "proxies",
            "plans",
            "craft/film",
            "craft/motion",
            "craft/photo",
            "craft/sound",
            "renders/previews",
            "renders/final",
        ] {
            fs::create_dir_all(path.join(sub))?;
        }
        for filename in ["comments.json", "assets.json"] {
            atomic_write(&path.join(filename), b"[]\n")?;
        }
        fs::File::create_new(path.join("history.jsonl"))?;
        let project = Self {
            root: path.canonicalize()?,
            settings,
        };
        project.save()?;
        Ok(project)
    }
    pub fn save(&self) -> Result<()> {
        atomic_write(
            &self.root.join("project.toml"),
            toml::to_string_pretty(&self.settings)?.as_bytes(),
        )
    }
}

/// Reject path traversal and existing symlinks before any agent-controlled IO.
/// Every caller supplies a path relative to this project's canonical root.
impl Project {
    pub fn scoped(&self, relative: &Path) -> Result<PathBuf> {
        let mut path = self.root.clone();
        ensure!(
            !relative.as_os_str().is_empty(),
            "Specify a file inside the project."
        );
        for part in relative.components() {
            let std::path::Component::Normal(name) = part else {
                anyhow::bail!("Choose a file inside this project.")
            };
            path.push(name);
            if let Ok(info) = fs::symlink_metadata(&path) {
                ensure!(
                    !info.is_symlink() && path.canonicalize()?.starts_with(&self.root),
                    "This link leaves the project. Choose a local file."
                );
            }
        }
        Ok(path)
    }
    pub fn record(&self, actor: &str, action: &str, detail: serde_json::Value) -> Result<()> {
        use std::{
            io::Write,
            time::{SystemTime, UNIX_EPOCH},
        };
        let mut file = fs::OpenOptions::new()
            .read(true)
            .append(true)
            .open(self.scoped(Path::new("history.jsonl"))?)?;
        file.lock()?;
        let entry = serde_json::json!({"time_ms":SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),"actor":actor,"action":action,"detail":detail});
        writeln!(file, "{entry}")?;
        file.sync_data()?;
        Ok(())
    }
    pub fn history(&self) -> Result<Vec<serde_json::Value>> {
        let path = self.scoped(Path::new("history.jsonl"))?;
        let file = fs::File::open(&path)?;
        file.lock_shared()?;
        std::io::read_to_string(&file)?
            .lines()
            .map(|l| Ok(serde_json::from_str(l)?))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn branding_is_complete() {
        assert!(!BRAND.name.trim().is_empty());
        for rgb in [&BRAND.accent, &BRAND.ink, &BRAND.paper] {
            assert_eq!(rgb.len(), 7);
            assert!(u32::from_str_radix(rgb.strip_prefix('#').unwrap(), 16).is_ok());
        }
        assert!(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(&BRAND.icon)
                .is_file()
        );
    }
    #[test]
    fn project_reopens_and_never_overwrites_an_existing_folder() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut p = Project::create(
            dir.path(),
            Settings {
                name: "Launch".into(),
                ..Default::default()
            },
        )?;
        p.settings.brief = "For founders".into();
        p.save()?;
        assert!(Project::create(dir.path(), Settings::default()).is_err());
        assert_eq!(Project::open(dir.path())?.settings, p.settings);
        assert!(p.root.join("renders/previews").is_dir());
        Ok(())
    }
}
