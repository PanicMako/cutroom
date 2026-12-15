//! Release locks are separate from the signed, distributable module catalog.
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Debug)]
pub struct Release {
    pub repo: String,
    pub tag: String,
    pub commit: String,
    pub macos_cli_sha256: String,
}
#[derive(Deserialize, Debug)]
pub struct Locks {
    pub shell_api: String,
    pub modules: BTreeMap<String, Release>,
}
pub fn pins() -> Locks {
    toml::from_str(include_str!("../../../modules/index.toml")).expect("check source pins")
}
#[test]
fn all_modules_have_full_immutable_pins() {
    let locks = pins();
    assert_eq!(locks.modules.len(), 6);
    for r in locks.modules.values() {
        assert!(r.repo.starts_with("storytold/"));
        assert!(r.tag.starts_with('v') && r.tag.contains('.'));
        for (s, n) in [(&r.commit, 40), (&r.macos_cli_sha256, 64)] {
            assert!(s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
}

mod archive;
mod catalog;
mod install;
pub use archive::{Inputs, package};
pub use catalog::{
    Artifact, Catalog, Manifest, Origin, Repository, TARGETS, build_version, platform,
};
pub use craft_adapter::App;
pub use craft_adapter::installation::{ModuleHome, Record, Source};
pub use install::{Action, Installed, Manager, required};

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum Error {
    #[error("The catalog signature is invalid. Check the module source and retry.")]
    Signature,
    #[error("The module catalog is invalid. Refresh it from a trusted source.")]
    Catalog,
    #[error("This catalog is older than the trusted copy. Refresh it from the publisher.")]
    Stale,
    #[error(
        "The module needs a different shell version. Update the app or select a compatible release."
    )]
    Incompatible,
    #[error(
        "There is no build for this computer. Choose a release for its processor and operating system."
    )]
    Target,
    #[error("The module download is incomplete or corrupt. Download it again.")]
    Integrity,
    #[error("The package contains invalid or missing files. Choose another release.")]
    Archive,
    #[error("The module download failed. Check the source address and your connection.")]
    Network,
    #[error("This module is in use. Close its tab and finish any exports, then retry.")]
    InUse,
    #[error(
        "The new module failed its health check. The previous installation was restored. Try another version."
    )]
    Health,
    #[error("The module could not be installed. Check its folder permissions and free disk space.")]
    Storage,
    #[error("This version is unavailable. Refresh the module catalog.")]
    Missing,
    #[error("There is no newer compatible version. Check for updates later.")]
    UpToDate,
    #[error("There is no earlier installation to restore. Install a compatible version first.")]
    NoRollback,
    #[error("This module is not installed. Choose Install to add it.")]
    NotInstalled,
    #[error("The module needs repair. Choose Reinstall to restore its files.")]
    Repair,
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Storage
    }
}
pub type Result<T> = std::result::Result<T, Error>;
