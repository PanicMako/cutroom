//! Release locks are separate from the signed, distributable module catalog.
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Deserialize, Debug)]
pub struct Release {
    pub repo: String,
    pub tag: String,
    pub commit: String,
    pub macos_cli_sha256: String,
    pub windows_x64_sha256: String,
    pub windows_arm64_sha256: String,
    pub linux_x64_sha256: String,
    pub linux_arm64_sha256: String,
}
#[derive(Deserialize, Debug)]
pub struct Locks {
    pub shell_api: String,
    pub bundle_revision: u32,
    pub modules: BTreeMap<String, Release>,
}
pub fn pins() -> &'static Locks {
    static PINS: LazyLock<Locks> = LazyLock::new(|| {
        toml::from_str(include_str!("../../../modules/index.toml")).expect("check source pins")
    });
    &PINS
}
