use super::*;
use crate::{
    App, Artifact, Catalog, Manifest, ModuleHome, Repository, ShellRelease, TARGETS,
    installer_formats,
};
use minisign::KeyPair;

/// The fixture signs a descriptor for an already downloaded installer. The
/// real client must never request an insecure URL or trust a key from argv.
pub(super) fn fixture(
    root: &Path,
    path: &Path,
    version: &Version,
) -> anyhow::Result<(Manager, Operation)> {
    let keys = KeyPair::generate_unencrypted_keypair()?;
    let mut release = ShellRelease {
        version: version.clone(),
        artifacts: Default::default(),
    };
    let mut sha = Sha256::new();
    let size = io::copy(&mut File::open(path)?, &mut sha)?;
    let hash = hex::encode(sha.finalize());
    for target in TARGETS {
        let files = installer_formats(target)
            .iter()
            .map(|fmt| {
                (
                    fmt.to_string(),
                    Artifact {
                        url: format!(
                            "https://example.org/releases/Cutroom-{version}-{target}.{fmt}"
                        ),
                        size,
                        sha256: hash.clone(),
                    },
                )
            })
            .collect();
        release.artifacts.insert(target.to_owned(), files);
    }
    let mut m = Manifest::pinned(App::Video, 3);
    m.artifacts.insert(
        platform(),
        Artifact {
            url: "video.tar.zst".into(),
            size: 4,
            sha256: "a".repeat(64),
        },
    );
    let catalog = Catalog {
        schema: 1,
        revision: 6,
        modules: vec![m],
        shell: Some(release),
    };
    let bytes = serde_json::to_vec(&catalog)?;
    let sig = minisign::sign(Some(&keys.pk), &keys.sk, bytes.as_slice(), None, None)?;
    fs::write(root.join("index.json"), bytes)?;
    fs::write(root.join("index.json.minisig"), sig.to_bytes())?;
    let repository = Repository::local(&root.join("index.json"), &keys.pk.to_base64())?;
    let manager = Manager::new(ModuleHome::isolated(root.join("profile")), Some(repository));
    let ticket = Operation::Install {
        version: version.clone(),
        format: native::FORMAT.to_string(),
        sha256: hash,
    };
    let installer = ticket.authorize(&manager, &Version::new(0, 0, 0))?;
    fs::create_dir_all(updates(&manager))?;
    fs::copy(path, manager.installer_path(&installer)?)?;
    Ok((manager, ticket))
}

#[test]
fn rechecks_the_bound_offer_and_every_downloaded_byte_before_install() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let folder = tmp.path().canonicalize()?;
    let copy = folder.join("download");
    fs::write(&copy, b"synthetic verified download")?;
    let version = Version::new(1, 0, 0);
    let old = Version::new(0, 9, 9);
    let (manager, op) = fixture(&folder, &copy, &version)?;
    let offer = op.authorize(&manager, &old)?;
    let mut different = op.clone();
    if let Operation::Install { sha256, .. } = &mut different {
        *sha256 = "c".repeat(64);
    }
    assert_eq!(
        different.authorize(&manager, &old),
        Err(Error::ChangedInstaller)
    );
    assert_eq!(
        op.authorize(&manager, &version),
        Err(Error::ChangedInstaller)
    );
    copy_checked(&manager, &offer, &folder.join("checked"))?;
    assert_eq!(fs::read(folder.join("checked"))?, fs::read(copy)?);
    let source = manager.installer_path(&offer)?;
    fs::write(&source, b"synthetic replaced download")?;
    assert_eq!(
        copy_checked(&manager, &offer, &folder.join("bad")),
        Err(Error::InstallerIntegrity)
    );
    fs::write(folder.join("index.json"), b"changed")?;
    assert_eq!(op.authorize(&manager, &old), Err(Error::Signature));
    Ok(())
}

#[test]
fn a_replacement_request_cannot_contain_commands_or_locations() {
    let invalid =
        r#"{"Install":{"format":"dmg","version":"0.2.0","sha256":"a","path":"/tmp/path"}}"#;
    assert!(serde_json::from_str::<Operation>(invalid).is_err());
}

#[test]
fn backups_include_file_names_and_reject_links() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let old = tmp.path().join("old");
    let new = tmp.path().join("new");
    fs::write(&old, b"first")?;
    let before = digest(tmp.path())?;
    fs::rename(&old, &new)?;
    assert_ne!(digest(tmp.path())?, before);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&new, old)?;
        assert_eq!(digest(tmp.path()), Err(Error::UnsafeUpdate));
    }
    Ok(())
}
