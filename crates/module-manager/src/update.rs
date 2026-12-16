//! Downloading only publishes a verified file. Explicit approval, clean document
//! shutdown and a separate updater process are required for replacement.
use crate::{App, Artifact, Catalog, Error, Manager, Result, archive, installer_formats};
use semver::Version;
use std::{fs, io::Read, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installer {
    pub version: Version,
    pub format: &'static str,
    target: String,
    pub(crate) artifact: Artifact,
}
impl Installer {
    pub fn size(&self) -> u64 {
        self.artifact.size
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorUpdate {
    pub app: App,
    pub installed: Version,
    pub offered: Version,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub app: App,
    pub version: Version,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Updates {
    pub revision: u64,
    pub offline: bool,
    pub installers: Vec<Installer>,
    pub editors: Vec<EditorUpdate>,
    pub offers: Vec<Offer>,
}

pub(crate) fn installers(
    catalog: &Catalog,
    target: &str,
    current: &Version,
) -> Result<Vec<Installer>> {
    let Some(release) = &catalog.shell else {
        return Ok(Vec::new());
    };
    if !release.version.cmp_precedence(current).is_gt()
        || (current.pre.is_empty() && !release.version.pre.is_empty())
    {
        return Ok(Vec::new());
    }
    let artifacts = release.artifacts.get(target).ok_or(Error::Target)?;
    installer_formats(target)
        .iter()
        .filter(|&&format| format != "json") // The Flatpak manifest is publisher metadata.
        .map(|&format| {
            Ok(Installer {
                version: release.version.clone(),
                target: target.to_owned(),
                format,
                artifact: artifacts.get(format).ok_or(Error::Target)?.clone(),
            })
        })
        .collect()
}

pub(crate) fn running_version() -> Version {
    env!("CARGO_PKG_VERSION")
        .parse()
        .expect("valid app version")
}

impl Manager {
    pub fn check_updates(&self) -> Result<Updates> {
        let catalog = self.catalog()?;
        let mut editors = Vec::new();
        let mut offers = Vec::new();
        for item in self.inventory()? {
            let Ok(module) = catalog.select(item.app, None, &self.api, &self.target) else {
                continue;
            };
            offers.push(Offer {
                app: item.app,
                version: module.version.clone(),
                bytes: module.compatible(&self.api, &self.target)?.size,
            });
            if let Some(installed) = item.version
                && installed < module.version
            {
                editors.push(EditorUpdate {
                    app: item.app,
                    installed,
                    offered: module.version.clone(),
                });
            }
        }
        Ok(Updates {
            revision: catalog.revision,
            offline: self
                .repository
                .as_ref()
                .is_some_and(crate::Repository::is_offline),
            installers: installers(&catalog, &self.target, &running_version())?,
            editors,
            offers,
        })
    }

    pub fn download_installer(
        &self,
        selected: &Installer,
        progress: impl FnMut(u64, u64) -> bool,
    ) -> Result<PathBuf> {
        let repository = self.repository.as_ref().ok_or(Error::Network)?;
        self.download_with(selected, progress, |artifact| repository.stream(artifact))
    }

    fn download_with<R: Read>(
        &self,
        selected: &Installer,
        progress: impl FnMut(u64, u64) -> bool,
        read: impl FnOnce(&Artifact) -> Result<R>,
    ) -> Result<PathBuf> {
        // Re-verify the signature and the replay counter even if the user
        // checked for updates only a moment ago. Match every signed field.
        let current = self.catalog()?;
        let choice = installers(&current, &self.target, &running_version())?
            .into_iter()
            .find(|candidate| candidate == selected)
            .ok_or(Error::ChangedInstaller)?;
        let directory = self.home.root.join("updates");
        fs::create_dir_all(&directory)?;
        let mut stage = tempfile::NamedTempFile::new_in(&directory)?;
        let artifact = &choice.artifact;
        archive::copy_verified(read(artifact)?, artifact, stage.as_file_mut(), progress).map_err(
            |e| {
                if e == Error::Integrity {
                    Error::InstallerIntegrity
                } else {
                    e
                }
            },
        )?;
        #[cfg(unix)]
        if choice.format == "AppImage" {
            use std::os::unix::fs::PermissionsExt;
            stage
                .as_file()
                .set_permissions(fs::Permissions::from_mode(0o700))?;
        }
        stage.as_file().sync_all()?;
        let dest = self.installer_path(&choice)?;
        stage.persist(&dest).map_err(|_| Error::Storage)?;
        Ok(dest)
    }

    pub(crate) fn installer_path(&self, choice: &Installer) -> Result<PathBuf> {
        let directory = self.home.root.join("updates");
        let name = project::BRAND.name.replace(' ', "-");
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '-') {
            return Err(Error::Storage);
        }
        let dest = directory.join(format!(
            "{name}-{}-{}.{}",
            choice.version, choice.target, choice.format
        ));
        Ok(dest)
    }
}

#[cfg(test)]
mod tests;
