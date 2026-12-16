//! Activation runs under the same lock that every desktop and MCP process
//! holds shared. The old target remains available until the new probe passes.
use crate::{
    App, Catalog, Error, ModuleHome, Record, Repository, Result, Source, archive, build_version,
    pins, platform,
};
use semver::Version;
use std::{fs, path::Path};

// The unscoped counter was written only by the original development build.
// This fingerprint identifies its old storage path. Trust is established by
// Repository::fetch before we ever consult this history.
const ORIGINAL_PUBLISHER: &str = "67e6c9a435477529aa1cc75733054fb8548f8acca14485ad1e3877b50c0016dc";

fn remember_revision(dir: &Path, publisher: &str, revision: u64) -> Result<()> {
    let path = dir.join(format!("catalog-revision-{publisher}"));
    let legacy = (publisher == ORIGINAL_PUBLISHER).then(|| dir.join("catalog-revision"));
    for prior in std::iter::once(&path).chain(legacy.as_ref()) {
        let text = match fs::read_to_string(prior) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        if revision < text.parse::<u64>().map_err(|_| Error::Stale)? {
            return Err(Error::Stale);
        }
    }
    project::atomic_write(&path, revision.to_string().as_bytes()).map_err(|_| Error::Storage)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Install,
    InstallVersion(Version),
    Disable,
    Enable,
    Uninstall,
    Reinstall,
    Update,
    Rollback,
}
impl Action {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Install | Self::InstallVersion(_) => "Install",
            Self::Disable => "Disable",
            Self::Enable => "Enable",
            Self::Uninstall => "Uninstall",
            Self::Reinstall => "Reinstall",
            Self::Update => "Update",
            Self::Rollback => "Roll back",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub app: App,
    pub version: Option<Version>,
    pub enabled: bool,
    pub previous: Option<Version>,
    pub last_used: Option<Version>,
    pub bundled: bool,
}
impl Installed {
    pub fn actions(&self) -> Vec<Action> {
        use Action::*;
        if self.version.is_none() {
            return vec![if self.last_used.is_some() {
                Reinstall
            } else {
                Install
            }];
        }
        let mut list = vec![
            if self.enabled { Disable } else { Enable },
            Update,
            Reinstall,
        ];
        if self.previous.is_some() {
            list.push(Rollback);
        }
        list.push(Uninstall);
        list
    }
}
#[derive(Clone)]
pub struct Manager {
    pub home: ModuleHome,
    pub repository: Option<Repository>,
    pub target: String,
    pub api: Version,
}
impl Manager {
    pub fn new(home: ModuleHome, repository: Option<Repository>) -> Self {
        Self {
            home,
            repository,
            target: platform(),
            api: pins().shell_api.parse().expect("valid shell API"),
        }
    }
    pub fn standard() -> Self {
        Self::new(ModuleHome::standard(), Repository::configured().ok())
    }
    fn version(&self, app: App, source: &Source) -> Option<Version> {
        let present = [false, true].into_iter().all(|cli| {
            self.home
                .binary(app, source, cli)
                .is_some_and(|p| p.is_file())
        });
        if !present {
            return None;
        }
        match source {
            Source::Removed => None,
            Source::Bundled => Some(build_version(app, pins().bundle_revision)),
            Source::Managed(v) => v.parse().ok(),
        }
    }
    pub fn status(&self, app: App) -> Result<Installed> {
        let state = self.home.record(app).map_err(|_| Error::Repair)?;
        let version = self.version(app, &state.active);
        let enabled =
            state.permits_start() && version.is_some() && self.home.resolve(app, true).is_some();
        Ok(Installed {
            app,
            version,
            enabled,
            previous: state.previous.as_ref().and_then(|p| self.version(app, p)),
            last_used: state.last_used.as_deref().and_then(|v| v.parse().ok()),
            bundled: state.active == Source::Bundled,
        })
    }
    pub fn inventory(&self) -> Result<Vec<Installed>> {
        craft_adapter::APPS
            .into_iter()
            .map(|app| self.status(app))
            .collect()
    }
    fn save(&self, app: App, state: &Record) -> Result<()> {
        project::save_json(&self.home.metadata(app), state).map_err(|_| Error::Storage)
    }
    pub(crate) fn catalog(&self) -> Result<Catalog> {
        let repository = self.repository.as_ref().ok_or(Error::Network)?;
        let catalog = repository.fetch()?;
        // Keep the highest authenticated revision across uninstalls.
        let dir = self.home.root.join("module-state");
        fs::create_dir_all(&dir)?;
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("catalog.lock"))?;
        lock.lock()?;
        remember_revision(&dir, &repository.publisher, catalog.revision)?;
        Ok(catalog)
    }
    pub fn available(&self) -> Result<Vec<crate::Manifest>> {
        Ok(self.catalog()?.modules)
    }
    fn link(&self, app: App, source: &Source) -> Result<()> {
        let folder = self.home.folder(app);
        let current = folder.join("current");
        match source {
            Source::Managed(v) => {
                let _: Version = v.parse().map_err(|_| Error::Repair)?;
                #[cfg(unix)]
                {
                    let next = folder.join(format!(".next-{}", uuid::Uuid::new_v4()));
                    std::os::unix::fs::symlink(v, &next)?;
                    if let Err(err) = fs::rename(&next, &current) {
                        let _ = fs::remove_file(next);
                        return Err(err.into());
                    }
                }
                // Windows directory symlinks require developer mode or
                // privileges. Use an atomically replaced pointer file there.
                #[cfg(not(unix))]
                project::atomic_write(&current, v.as_bytes()).map_err(|_| Error::Storage)?;
            }
            _ => {
                if current.symlink_metadata().is_ok() {
                    fs::remove_file(current)?;
                }
            }
        }
        Ok(())
    }
    fn probe(&self, app: App, source: &Source) -> Result<()> {
        let cli = self.home.binary(app, source, true).ok_or(Error::Health)?;
        let desktop = self.home.binary(app, source, false).ok_or(Error::Health)?;
        for binary in [&desktop, &cli] {
            crate::verify_executable(binary, &self.target).map_err(|_| Error::Health)?;
        }
        let scratch = tempfile::tempdir()?;
        app.health_check(&cli, scratch.path())
            .map_err(|_| Error::Health)?;
        Ok(())
    }
    fn activate(&self, app: App, old: &Record, next: &Record) -> Result<()> {
        self.link(app, &next.active)?;
        let result = self
            .probe(app, &next.active)
            .and_then(|_| self.save(app, next));
        if result.is_err() {
            self.link(app, &old.active)?;
        }
        result
    }
    fn prune(&self, app: App, state: &Record) -> Result<()> {
        let folder = self.home.folder(app);
        if !folder.exists() {
            return Ok(());
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !entry.file_type()?.is_dir() || name.parse::<Version>().is_err() {
                continue;
            }
            let source = Source::Managed(name);
            if source != state.active && state.previous.as_ref() != Some(&source) {
                fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(())
    }
    pub fn apply(&self, app: App, action: Action) -> Result<Installed> {
        let lease = self.home.lock_file(app).map_err(|_| Error::Storage)?;
        lease.try_lock().map_err(|_| Error::InUse)?;
        let old = self.home.record(app).map_err(|_| Error::Repair)?;
        let mut next = old.clone();
        let installed = self.version(app, &old.active);
        match action {
            Action::Disable | Action::Enable => {
                if installed.is_none() {
                    return Err(Error::NotInstalled);
                }
                next.disabled = matches!(action, Action::Disable);
                if !next.disabled {
                    self.link(app, &old.active)?;
                    self.probe(app, &old.active)?;
                }
                self.save(app, &next)?;
            }
            Action::Uninstall => {
                next.last_used = installed
                    .as_ref()
                    .map(ToString::to_string)
                    .or(old.last_used.clone());
                next.active = Source::Removed;
                next.disabled = false;
                next.previous = None;
                self.save(app, &next)?;
                let folder = self.home.folder(app);
                if folder.exists() {
                    fs::remove_dir_all(folder)?;
                }
            }
            Action::Rollback => {
                let back = old.previous.clone().ok_or(Error::NoRollback)?;
                let version = self.version(app, &back).ok_or(Error::NoRollback)?;
                next.active = back;
                next.last_used = Some(version.to_string());
                next.previous = Some(old.active.clone());
                self.activate(app, &old, &next)?;
            }
            Action::Install | Action::InstallVersion(_) | Action::Reinstall | Action::Update => {
                let last = installed
                    .clone()
                    .or_else(|| old.last_used.as_ref().and_then(|v| v.parse().ok()));
                // Removing a built-in editor leaves the read-only signed app
                // intact. Restore its original binaries even without a network.
                if action == Action::Reinstall
                    && old.active == Source::Removed
                    && last.is_some()
                    && self.version(app, &Source::Bundled) == last
                {
                    next.active = Source::Bundled;
                    next.disabled = false;
                    self.activate(app, &old, &next)?;
                    return self.status(app);
                }
                let catalog = self.catalog()?;
                let exact = match &action {
                    Action::InstallVersion(v) => Some(v),
                    Action::Reinstall => last.as_ref(),
                    _ => None,
                };
                let select = |version| catalog.select(app, version, &self.api, &self.target);
                let manifest = match select(exact) {
                    Err(Error::Missing | Error::Incompatible | Error::Target)
                        if action == Action::Reinstall =>
                    {
                        let latest = select(None)?;
                        if last.as_ref().is_some_and(|v| v > &latest.version) {
                            return Err(Error::OlderRelease);
                        }
                        latest
                    }
                    result => result?,
                };
                if matches!(action, Action::Update | Action::Install)
                    && installed.as_ref().is_some_and(|v| v >= &manifest.version)
                {
                    return Err(Error::UpToDate);
                }
                let artifact = manifest.compatible(&self.api, &self.target)?;
                let folder = self.home.folder(app);
                fs::create_dir_all(&folder)?;
                let stage = tempfile::tempdir_in(&folder)?;
                let download = self
                    .repository
                    .as_ref()
                    .ok_or(Error::Network)?
                    .stream(artifact)?;
                archive::receive(download, artifact, stage.path(), manifest)?;
                let version = manifest.version.to_string();
                let dest = folder.join(&version);
                next.active = Source::Managed(version.clone());
                next.last_used = Some(version);
                if matches!(
                    action,
                    Action::Install | Action::Reinstall | Action::InstallVersion(_)
                ) {
                    next.disabled = false;
                }
                if old.active != next.active && installed.is_some() {
                    next.previous = Some(old.active.clone());
                }
                // A same-version repair still gets a fresh verified directory.
                // Save the prior copy until both probe and metadata commit succeed.
                let backup = tempfile::tempdir_in(&folder)?;
                let prior = backup.path().join("previous");
                if dest.exists() {
                    fs::rename(&dest, &prior)?;
                }
                let mut moved = false;
                let result = (|| -> Result<()> {
                    fs::rename(stage.path(), &dest)?;
                    moved = true;
                    self.activate(app, &old, &next)
                })();
                if let Err(error) = result {
                    if moved {
                        fs::remove_dir_all(&dest)?;
                    }
                    if prior.exists() {
                        fs::rename(prior, &dest)?;
                    }
                    return Err(error);
                }
                self.prune(app, &next)?;
            }
        }
        self.status(app)
    }
}
/// Scan editable project outputs only. A missing module must never stop
/// playback of an already delivered movie.
pub fn required(root: &Path) -> Vec<App> {
    fn contains(folder: &Path, extension: &str) -> bool {
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                entry.file_type().is_ok_and(|ty| {
                    (ty.is_file()
                        && entry
                            .path()
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension)))
                        || (ty.is_dir() && contains(&entry.path(), extension))
                })
            })
    }
    let dirs = [
        ("film", "fcproj"),
        ("motion", "ecproj"),
        ("photo", "psd"),
        ("sound", "scraft"),
        ("vector", "vectorcraft"),
        ("animation", "anicraft"),
    ];
    craft_adapter::APPS
        .into_iter()
        .zip(dirs)
        .filter_map(|(app, (dir, extension))| {
            contains(&root.join("craft").join(dir), extension).then_some(app)
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_development_key_inherits_the_original_revision() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::write(root.join("catalog-revision"), "100")?;
        let check = |revision| remember_revision(root, ORIGINAL_PUBLISHER, revision);
        assert_eq!(check(99), Err(Error::Stale));
        check(100)?;
        check(101)?;
        assert_eq!(check(100), Err(Error::Stale));
        remember_revision(root, &"b".repeat(64), 1)?;
        assert_eq!(check(100), Err(Error::Stale));
        Ok(())
    }

    #[test]
    fn tombstones_and_leases_block_all_launches() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = ModuleHome::isolated(tmp.path());
        let manager = Manager::new(home.clone(), None);
        let app = App::Video;
        let shared = home.lease(app)?;
        assert_eq!(manager.apply(app, Action::Uninstall), Err(Error::InUse));
        drop(shared);
        let state = manager.apply(app, Action::Uninstall)?;
        assert!(state.version.is_none() && !state.enabled);
        assert!(home.lease(app).is_err());
        for cli in [true, false] {
            assert!(home.resolve(app, cli).is_none());
        }
        assert_eq!(manager.apply(app, Action::Enable), Err(Error::NotInstalled));
        Ok(())
    }
    #[test]
    fn projects_only_request_modules_with_editable_content() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let p = project::Project::create(tmp.path(), project::Settings::default())?;
        assert!(required(&p.root).is_empty());
        fs::write(p.root.join("craft/motion/card.ecproj"), "edit")?;
        assert_eq!(required(&p.root), [App::Motion]);
        fs::create_dir_all(p.root.join("craft/sound/tones/v1"))?;
        fs::write(p.root.join("craft/sound/tones/v1/fx.wav"), "tone")?;
        fs::write(p.root.join("craft/photo/cover-1.png"), "still")?;
        assert_eq!(required(&p.root), [App::Motion]);
        fs::create_dir_all(p.root.join("craft/sound/v1"))?;
        fs::write(p.root.join("craft/sound/v1/mix.scraft"), "edit")?;
        assert_eq!(required(&p.root), [App::Motion, App::Sound]);
        Ok(())
    }
}
