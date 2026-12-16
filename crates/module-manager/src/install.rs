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
    /// The read-only copy remains restorable even while its tab is removed.
    pub included_version: Option<Version>,
    /// Active executable bytes. The signed app's built-ins cannot be deleted in place.
    pub installed_bytes: u64,
    /// Space reclaimable by deleting downloaded editors, including rollback copies.
    pub managed_bytes: u64,
    pub repair: bool,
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
        let mut list = Vec::new();
        if !self.repair {
            list.push(if self.enabled { Disable } else { Enable });
        }
        list.extend([Update, Reinstall]);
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
    // Read managed manifests on a worker. A legacy install can be replaced
    // or deleted, but must never open a separate window in the new host.
    fn compatible(&self, app: App, source: &Source) -> bool {
        let Source::Managed(version) = source else {
            return *source == Source::Bundled;
        };
        let Some(bin) = self.home.binary(app, source, false) else {
            return false;
        };
        let Some(folder) = bin.parent().and_then(Path::parent) else {
            return false;
        };
        fs::read_to_string(folder.join("module.toml"))
            .ok()
            .and_then(|s| toml::from_str::<crate::Manifest>(&s).ok())
            .is_some_and(|m| {
                m.id == app
                    && m.version.to_string() == *version
                    && m.validate().is_ok()
                    && m.supports_pane(&self.api, &self.target)
            })
    }

    fn installed_bytes(&self, app: App, source: &Source) -> u64 {
        [false, true]
            .into_iter()
            .filter_map(|cli| {
                self.home
                    .binary(app, source, cli)?
                    .metadata()
                    .ok()
                    .map(|m| m.len())
            })
            .sum()
    }

    pub fn status(&self, app: App) -> Result<Installed> {
        let state = self.home.record(app).map_err(|_| Error::Repair)?;
        let version = self.version(app, &state.active);
        let repair = matches!(state.active, Source::Managed(_))
            && (version.is_none()
                || !self.compatible(app, &state.active)
                || !matches!(&state.active, Source::Managed(v) if self.home.current(app).ok().flatten().as_ref() == Some(v)));
        let enabled = !repair
            && state.permits_start()
            && version.is_some()
            && self.home.resolve(app, true).is_some();
        let included_version = self.version(app, &Source::Bundled);
        Ok(Installed {
            app,
            version,
            enabled,
            previous: state
                .previous
                .as_ref()
                .filter(|p| self.compatible(app, p))
                .and_then(|p| self.version(app, p)),
            last_used: state.last_used.as_deref().and_then(|v| v.parse().ok()),
            bundled: state.active == Source::Bundled && included_version.is_some(),
            included_version,
            installed_bytes: self.installed_bytes(app, &state.active),
            managed_bytes: directory_bytes(&self.home.folder(app)),
            repair,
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
    /// A detached, offline catalog can move with the user. Bind its location
    /// to this build’s public key and verify it before remembering anything.
    pub fn locate_offline(&self, folder: &Path) -> Result<crate::Updates> {
        if self
            .repository
            .as_ref()
            .is_some_and(|repo| !repo.is_offline())
            || project::resources().is_some_and(|r| r.join("catalog/index.json").is_file())
        {
            return Err(Error::Location);
        }
        self.locate_with_key(folder, Repository::trusted_key())
    }
    fn locate_with_key(&self, folder: &Path, key: &str) -> Result<crate::Updates> {
        let folder = folder.canonicalize()?;
        let index = folder.join("index.json");
        let mut next = self.clone();
        next.repository = Some(Repository::local(&index, key)?);
        let updates = next.check_updates()?;
        if updates.offers.len() != craft_adapter::APPS.len() || !updates.offline {
            return Err(Error::Incompatible);
        }
        project::save_json(&Repository::selection(&self.home.root, key), &folder)
            .map_err(|_| Error::Storage)?;
        Ok(updates)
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
        if !self.compatible(app, source) {
            return Err(Error::Repair);
        }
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
        self.apply_with_progress(app, action, |_, _| true)
    }
    /// The callback sees (received, signed total) bytes and may stop the transfer.
    /// No active paths change until the entire payload has passed verification.
    pub fn apply_with_progress(
        &self,
        app: App,
        action: Action,
        mut progress: impl FnMut(u64, u64) -> bool,
    ) -> Result<Installed> {
        let _lease = self
            .home
            .try_exclusive(app)
            .map_err(|_| Error::Storage)?
            .ok_or(Error::InUse)?;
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
                    && matches!(old.active, Source::Removed | Source::Bundled)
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
                archive::receive_with_progress(
                    download,
                    artifact,
                    stage.path(),
                    manifest,
                    &mut progress,
                )?;
                if !progress(artifact.size, artifact.size) {
                    return Err(Error::Cancelled);
                }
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
                if old.active != next.active
                    && installed.is_some()
                    && self.compatible(app, &old.active)
                {
                    next.previous = Some(old.active.clone());
                } else if next.previous.as_ref() == Some(&next.active) {
                    next.previous = None;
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
// Do not follow the "current" symlink or count its target twice. Only the
// managed directory is reclaimable. In particular, never walk the app bundle.
fn directory_bytes(root: &Path) -> u64 {
    let mut pending = vec![root.to_owned()];
    let mut bytes = 0u64;
    while let Some(path) = pending.pop() {
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if meta.is_file() {
            bytes = bytes.saturating_add(meta.len());
        } else if meta.is_dir()
            && let Ok(entries) = fs::read_dir(path)
        {
            pending.extend(entries.flatten().map(|e| e.path()));
        }
    }
    bytes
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
    fn a_detached_editor_folder_follows_the_build_key_and_rejects_other_publishers()
    -> anyhow::Result<()> {
        use crate::{Artifact, Manifest};
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let profile = root.join("profile");
        let external = root.join("signed media");
        let other = root.join("another copy");
        let resources = root.join("Apps/Suite.app/Contents/Resources");
        let manager = Manager::new(ModuleHome::isolated(&profile), None);
        let sign = |directory: &Path| -> anyhow::Result<String> {
            fs::create_dir_all(directory)?;
            let keys = minisign::KeyPair::generate_unencrypted_keypair()?;
            let modules = craft_adapter::APPS
                .into_iter()
                .map(|app| {
                    let mut m = Manifest::pinned(app, 3);
                    m.artifacts.insert(
                        platform(),
                        Artifact {
                            url: format!("{}.tar.zst", app.id()),
                            size: 100,
                            sha256: "1".repeat(64),
                        },
                    );
                    m
                })
                .collect();
            let data = serde_json::to_vec(&Catalog {
                schema: 1,
                revision: 7,
                modules,
                shell: None,
            })?;
            let sig = minisign::sign(Some(&keys.pk), &keys.sk, data.as_slice(), None, None)?;
            fs::write(directory.join("index.json"), data)?;
            fs::write(directory.join("index.json.minisig"), sig.to_bytes())?;
            fs::write(directory.join("index.pub"), keys.pk.to_base64())?;
            Ok(keys.pk.to_base64())
        };
        let key = sign(&external)?;
        let foreign = sign(&other)?;
        let location = || Repository::local_source(&resources, &profile, &key);
        assert_eq!(manager.locate_with_key(&other, &key), Err(Error::Signature));
        assert_ne!(location(), other.join("index.json"));
        assert_eq!(manager.locate_with_key(&external, &key)?.offers.len(), 6);
        assert_eq!(location(), external.join("index.json"));
        assert_ne!(
            Repository::local_source(&resources, &profile, &foreign),
            location()
        );
        assert_eq!(manager.locate_with_key(&other, &key), Err(Error::Signature));
        assert_eq!(location(), external.join("index.json"));
        fs::create_dir_all(resources.join("catalog"))?;
        fs::write(resources.join("catalog/index.json"), b"embedded")?;
        assert_eq!(location(), resources.join("catalog/index.json"));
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
