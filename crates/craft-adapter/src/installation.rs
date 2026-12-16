//! The launcher and installer share one record and one process lease per app.
//! Uninstall tombstones prevent a fallback to a bundled copy or PATH.
use crate::App;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Bundled,
    Managed(String),
    Removed,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Record {
    pub active: Source,
    pub previous: Option<Source>,
    pub disabled: bool,
    pub last_used: Option<String>,
}
impl Record {
    pub fn permits_start(&self) -> bool {
        !self.disabled && self.active != Source::Removed
    }
}

#[derive(Clone, Debug)]
pub struct ModuleHome {
    pub root: PathBuf,
    bundled: Option<PathBuf>,
    cli: Option<PathBuf>,
}
impl ModuleHome {
    /// An isolated installation. No user or development binaries are considered.
    pub fn isolated(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            bundled: None,
            cli: None,
        }
    }
    /// Point an isolated profile at an explicit read-only editor distribution.
    pub fn with_bundle(root: impl Into<PathBuf>, bundle: impl Into<PathBuf>) -> Self {
        Self {
            bundled: Some(bundle.into()),
            ..Self::isolated(root)
        }
    }
    pub fn standard() -> Self {
        let root = env::var_os("CUTROOM_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                directories::ProjectDirs::from("studio", "", &project::BRAND.name)
                    .map(|d| d.data_local_dir().into())
            })
            .unwrap_or_else(|| env::temp_dir().join(&project::BRAND.name));
        if env::var_os("CUTROOM_MANAGED_ONLY").is_some() {
            return Self::isolated(root);
        }
        let bin = env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let bundle = bin.as_ref().and_then(|p| {
            [
                p.join("modules"),
                p.join("../Resources/modules"),
                p.join("../lib/cutroom/modules"),
            ]
            .into_iter()
            .find(|v| v.is_dir())
        });
        let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/bin");
        let bundled = env::var_os("CUTROOM_MODULE_DIR")
            .map(PathBuf::from)
            .or_else(|| project::resources().map(|root| root.join("modules")))
            .or(bundle)
            .or_else(|| dev.is_dir().then_some(dev));
        Self {
            root,
            bundled,
            cli: env::var_os("CUTROOM_CLI_DIR").map(PathBuf::from),
        }
    }
    pub fn folder(&self, app: App) -> PathBuf {
        self.root.join("modules").join(app.id())
    }
    pub fn metadata(&self, app: App) -> PathBuf {
        self.root
            .join("module-state")
            .join(format!("{}.json", app.id()))
    }
    pub fn record(&self, app: App) -> Result<Record> {
        match fs::read(self.metadata(app)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Record::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn lock_file(&self, app: App) -> Result<File> {
        let path = self.metadata(app).with_extension("lock");
        fs::create_dir_all(path.parent().unwrap())?;
        Ok(File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?)
    }
    pub fn lease(&self, app: App) -> Result<File> {
        let lock = self.lock_file(app)?;
        lock.try_lock_shared()
            .context("The module is being updated. Retry in a moment.")?;
        let record = self.record(app)?;
        ensure!(
            record.permits_start(),
            "Enable or reinstall {app:?} in Modules."
        );
        if let Source::Managed(version) = &record.active {
            ensure!(
                self.current(app)?.as_deref() == Some(version.as_str()),
                "Repair {app:?} in Modules before opening it."
            );
        }
        Ok(lock)
    }
    pub fn current(&self, app: App) -> Result<Option<String>> {
        let path = self.folder(app).join("current");
        #[cfg(unix)]
        let read = fs::read_link(path).map(|p| p.to_string_lossy().into_owned());
        #[cfg(not(unix))]
        let read = fs::read_to_string(path);
        match read {
            Ok(value) => Ok(Some(value)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    pub fn binary(&self, app: App, source: &Source, cli: bool) -> Option<PathBuf> {
        let exe = app.executable(cli);
        match source {
            Source::Removed => None,
            Source::Managed(v) => {
                if v.is_empty()
                    || v == "."
                    || v == ".."
                    || !v
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b".+-".contains(&c))
                {
                    return None;
                }
                Some(self.folder(app).join(v).join("bin").join(exe))
            }
            Source::Bundled => {
                if cli && let Some(dir) = &self.cli {
                    return Some(dir.join(exe));
                }
                if let Some(base) = &self.bundled {
                    let in_bundle = base.join(app.id()).join("bin").join(&exe);
                    if in_bundle.is_file() {
                        return Some(in_bundle);
                    }
                    let flat = base.join(&exe);
                    if flat.is_file() {
                        return Some(flat);
                    }
                }
                None
            }
        }
    }
    pub fn resolve(&self, app: App, cli: bool) -> Option<PathBuf> {
        let record = self.record(app).ok()?;
        if !record.permits_start() {
            return None;
        }
        if let Source::Managed(v) = &record.active
            && self.current(app).ok().flatten().as_ref() != Some(v)
        {
            return None;
        }
        self.binary(app, &record.active, cli)
            .filter(|p| p.is_file())
    }
}
impl App {
    pub fn id(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Motion => "motion",
            Self::Photo => "photo",
            Self::Sound => "sound",
            Self::Vector => "vector",
            Self::Animation => "animation",
        }
    }
    pub fn executable(self, cli: bool) -> String {
        self.executable_for(cli, cfg!(windows))
    }
    pub fn executable_for(self, cli: bool, windows: bool) -> String {
        format!(
            "{}{}{}",
            self.slug(),
            if cli { "-cli" } else { "" },
            if windows { ".exe" } else { "" }
        )
    }
    pub fn lease(self) -> Result<File> {
        ModuleHome::standard().lease(self)
    }
    pub fn desktop(self) -> PathBuf {
        ModuleHome::standard()
            .resolve(self, false)
            .unwrap_or_default()
    }
    pub fn cli(self) -> PathBuf {
        ModuleHome::standard()
            .resolve(self, true)
            .unwrap_or_default()
    }
}
