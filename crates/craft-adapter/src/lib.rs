//! The only boundary from the rest of the workspace to upstream applications.
mod transport;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
pub use transport::{Control, Endpoint, Mcp};

#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum App {
    Video,
    Motion,
    Photo,
    Sound,
    Vector,
    Animation,
}
pub const APPS: [App; 6] = [
    App::Video,
    App::Motion,
    App::Photo,
    App::Sound,
    App::Vector,
    App::Animation,
];
impl App {
    pub fn slug(self) -> &'static str {
        match self {
            Self::Video => "filmcraft",
            Self::Motion => "effectcraft",
            Self::Photo => "photocraft",
            Self::Sound => "soundcraft",
            Self::Vector => "vectorcraft",
            Self::Animation => "anicraft",
        }
    }
    pub fn desktop(self) -> PathBuf {
        let exe = format!("{}{}", self.slug(), std::env::consts::EXE_SUFFIX);
        if let Some(dir) = std::env::var_os("CUTROOM_MODULE_DIR") {
            return PathBuf::from(dir).join(exe);
        }
        self.cli().with_file_name(exe)
    }
    pub fn cli(self) -> PathBuf {
        let exe = format!("{}-cli{}", self.slug(), std::env::consts::EXE_SUFFIX);
        if let Some(path) = std::env::var_os("CUTROOM_CLI_DIR") {
            return PathBuf::from(path).join(exe);
        }
        let local = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../third_party/bin")
            .join(&exe);
        if local.is_file() { local } else { exe.into() }
    }
    pub fn headless_args(self, root: &std::path::Path) -> Vec<std::ffi::OsString> {
        let flags = match self {
            Self::Photo | Self::Vector => vec!["mcp", "--headless"],
            _ => vec!["mcp"],
        };
        let mut args: Vec<_> = flags.into_iter().map(std::ffi::OsString::from).collect();
        if self != Self::Video {
            for flag in ["--automation-read-root", "--automation-write-root"] {
                args.push(flag.into());
                args.push(root.into());
            }
        }
        args
    }
}
#[test]
fn upstream_names_match_unique_locked_repositories() {
    let pins: toml::Value = toml::from_str(include_str!("../../../modules/index.toml")).unwrap();
    let mut repos = std::collections::HashSet::new();
    for app in APPS {
        let id = serde_json::to_value(app).unwrap();
        assert_eq!(
            pins["modules"][id.as_str().unwrap()]["repo"].as_str(),
            Some(format!("storytold/{}", app.slug()).as_str())
        );
        assert!(repos.insert(app.slug()));
    }
}

mod intent;
mod session;
pub use intent::{Delivery, Intent, Placement, Transform};
pub use session::{CommandEntry, Session, inspect_sequence};
