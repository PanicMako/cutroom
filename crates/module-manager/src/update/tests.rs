use super::*;
use crate::{Manifest, ModuleHome, Repository, ShellRelease, TARGETS};
use minisign::KeyPair;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const BODY: &[u8] = b"local installer verification";

struct Feed {
    dir: TempDir,
    keys: KeyPair,
    catalog: Catalog,
    manager: Manager,
}
impl Feed {
    fn new() -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        let keys = KeyPair::generate_unencrypted_keypair()?;
        let buyer = Repository::local(&dir.path().join("index.json"), &keys.pk.to_base64())?;
        let mut manager = Manager::new(
            ModuleHome::isolated(dir.path().join("profile")),
            Some(buyer),
        );
        manager.target = "macos-aarch64".to_owned();
        let mut module = Manifest::pinned(App::Photo, 42);
        module.artifacts.insert(
            manager.target.clone(),
            Artifact {
                url: "Photo.tar.zst".into(),
                size: 4,
                sha256: "f".repeat(64),
            },
        );
        let artifacts =
            TARGETS
                .into_iter()
                .map(|target| {
                    let files = installer_formats(target).iter().map(|&format| {
                (format.to_owned(), Artifact {
                    url: format!("https://example.org/releases/Studio-1.2.3-{target}.{format}"),
                    size: BODY.len() as u64,
                    sha256: hex::encode(Sha256::digest(BODY)),
                })
            }).collect();
                    (target.to_owned(), files)
                })
                .collect();
        let catalog = Catalog {
            schema: 1,
            revision: 10,
            modules: vec![module],
            shell: Some(ShellRelease {
                version: Version::new(999, 2, 3),
                artifacts,
            }),
        };
        let result = Self {
            dir,
            keys,
            catalog,
            manager,
        };
        result.publish()?;
        Ok(result)
    }
    fn publish(&self) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec(&self.catalog)?;
        let signature = minisign::sign(
            Some(&self.keys.pk),
            &self.keys.sk,
            bytes.as_slice(),
            None,
            None,
        )?;
        fs::write(self.dir.path().join("index.json"), bytes)?;
        fs::write(
            self.dir.path().join("index.json.minisig"),
            signature.to_bytes(),
        )?;
        Ok(())
    }
}
#[test]
fn promoting_a_publisher_to_the_checkout_cannot_reset_its_revision() -> anyhow::Result<()> {
    // A previous release already knew this publisher via its build environment.
    // This release contains the same public key in the source distribution.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let key = fs::read_to_string(root.join("index.pub"))?;
    let repo = Repository::local(&root.join("index.json"), &key)?;
    let revision = repo.fetch()?.revision;
    let profile = tempfile::tempdir()?;
    let dir = profile.path().join("module-state");
    fs::create_dir(&dir)?;
    let publisher = hex::encode(Sha256::digest(key.trim()));
    let counter = dir.join(format!("catalog-revision-{publisher}"));
    fs::write(&counter, (revision + 1).to_string())?;
    let manager = Manager::new(ModuleHome::isolated(profile.path()), Some(repo));
    assert_eq!(manager.check_updates(), Err(Error::Stale));
    assert_eq!(fs::read_to_string(counter)?, (revision + 1).to_string());
    Ok(())
}

#[test]
fn revision_history_follows_the_publisher_across_mirrors_and_builds() -> anyhow::Result<()> {
    let mut offline = Feed::new()?;
    let mut published = Feed::new()?;
    published.manager.home = offline.manager.home.clone();
    offline.catalog.revision = 500;
    offline.publish()?;
    assert_eq!(offline.manager.check_updates()?.revision, 500);
    // Another distribution may have been built before the offline copy.
    assert_eq!(published.manager.check_updates()?.revision, 10);
    // A different URL and public key comment must not let the same signer
    // move backwards. Keep both publisher histories after switching back.
    offline.catalog.revision = 499;
    offline.publish()?;
    let mirror = published.dir.path().join("mirror");
    fs::create_dir(&mirror)?;
    for name in ["index.json", "index.json.minisig"] {
        fs::copy(offline.dir.path().join(name), mirror.join(name))?;
    }
    offline.manager.repository = Some(Repository::local(
        &mirror.join("index.json"),
        &format!(
            "untrusted comment: mirror\n{}\n",
            offline.keys.pk.to_base64()
        ),
    )?);
    assert_eq!(offline.manager.check_updates(), Err(Error::Stale));
    published.catalog.revision = 9;
    published.publish()?;
    assert_eq!(published.manager.check_updates(), Err(Error::Stale));
    Ok(())
}
#[test]
fn offer_is_native_and_does_not_include_metadata_or_downgrades() -> anyhow::Result<()> {
    let mut feed = Feed::new()?;
    for target in TARGETS {
        feed.manager.target = target.to_owned();
        let updates = feed.manager.check_updates()?;
        let formats = updates
            .installers
            .iter()
            .map(|f| f.format)
            .collect::<Vec<_>>();
        assert_eq!(
            formats,
            if target.starts_with("macos") {
                vec!["dmg"]
            } else if target.starts_with("windows") {
                vec!["msi"]
            } else {
                vec!["AppImage", "deb", "flatpak"]
            }
        );
        assert!(
            updates
                .installers
                .iter()
                .all(|f| f.target == target && f.size() == BODY.len() as u64)
        );
        assert!(updates.offline && updates.editors.is_empty());
    }
    let version = "4.0.0".parse()?;
    for v in ["3.9.9", "4.0.0+other", "4.1.0-rc.1"] {
        feed.catalog.shell.as_mut().unwrap().version = v.parse()?;
        assert!(installers(&feed.catalog, "macos-aarch64", &version)?.is_empty());
    }
    Ok(())
}
#[test]
fn only_complete_verified_bytes_are_published_and_cancellation_is_clean() -> anyhow::Result<()> {
    let feed = Feed::new()?;
    let manager = &feed.manager;
    let selected = &manager.check_updates()?.installers[0];
    let mut seen = Vec::new();
    let path = manager.download_with(
        selected,
        |n, total| {
            seen.push((n, total));
            true
        },
        |_| Ok(BODY),
    )?;
    let len = BODY.len() as u64;
    assert_eq!(seen.first(), Some(&(0, len)));
    assert_eq!(seen.last(), Some(&(len, len)));
    assert_eq!(path.extension().unwrap(), "dmg");
    assert_eq!(fs::read(&path)?, BODY);
    let mut corrupt = BODY.to_vec();
    corrupt[7] ^= 1;
    for bytes in [corrupt.as_slice(), &BODY[..5], &[0u8; 75][..]] {
        assert_eq!(
            manager.download_with(selected, |_, _| true, |_| Ok(bytes)),
            Err(Error::InstallerIntegrity)
        );
    }
    assert_eq!(
        manager.download_with(selected, |n, _| n == 0, |_| Ok(BODY)),
        Err(Error::Cancelled)
    );
    assert_eq!(fs::read(&path)?, BODY);
    assert_eq!(fs::read_dir(path.parent().unwrap())?.count(), 1);
    Ok(())
}
#[test]
fn installer_rechecks_signature_target_revision_and_offer_before_fetching() -> anyhow::Result<()> {
    let mut feed = Feed::new()?;
    let selected = feed.manager.check_updates()?.installers.remove(0);
    let never = |_: &Artifact| -> Result<&[u8]> { panic!("invalid offer reached the network") };
    feed.manager.target = "linux-aarch64".to_owned();
    assert_eq!(
        feed.manager.download_with(&selected, |_, _| true, never),
        Err(Error::ChangedInstaller)
    );
    feed.manager.target = "macos-aarch64".to_owned();
    feed.catalog.revision = 9;
    feed.publish()?;
    assert_eq!(
        feed.manager.download_with(&selected, |_, _| true, never),
        Err(Error::Stale)
    );
    feed.catalog.revision = 11;
    feed.catalog
        .shell
        .as_mut()
        .unwrap()
        .artifacts
        .get_mut("macos-aarch64")
        .unwrap()
        .get_mut("dmg")
        .unwrap()
        .sha256 = "f".repeat(64);
    feed.publish()?;
    assert_eq!(
        feed.manager.download_with(&selected, |_, _| true, never),
        Err(Error::ChangedInstaller)
    );
    feed.catalog.revision = 12;
    feed.catalog.shell.as_mut().unwrap().version.patch += 1;
    feed.publish()?;
    assert_eq!(
        feed.manager.download_with(&selected, |_, _| true, never),
        Err(Error::ChangedInstaller)
    );
    fs::write(feed.dir.path().join("index.json"), b"tampered")?;
    assert_eq!(
        feed.manager.download_with(&selected, |_, _| true, never),
        Err(Error::Signature)
    );
    assert!(!feed.manager.home.root.join("updates").exists());
    Ok(())
}
#[test]
fn rejects_signed_insecure_sources_and_missing_platforms() -> anyhow::Result<()> {
    let mut feed = Feed::new()?;
    for url in [
        "http://127.0.0.1/app-macos-aarch64.dmg",
        "file:///tmp/fake-macos-aarch64.dmg",
        "https://example.org/app-windows-aarch64.msi",
    ] {
        feed.catalog
            .shell
            .as_mut()
            .unwrap()
            .artifacts
            .get_mut("macos-aarch64")
            .unwrap()
            .get_mut("dmg")
            .unwrap()
            .url = url.into();
        feed.publish()?;
        assert_eq!(feed.manager.check_updates(), Err(Error::Catalog));
    }
    feed.catalog
        .shell
        .as_mut()
        .unwrap()
        .artifacts
        .remove("macos-aarch64");
    feed.publish()?;
    assert_eq!(feed.manager.check_updates(), Err(Error::Catalog));
    Ok(())
}
