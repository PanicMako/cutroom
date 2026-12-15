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
