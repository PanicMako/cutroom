//! Publisher-side operations. Private signing keys are never saved to disk.
use crate::root;
use anyhow::{Context, Result, ensure};
use craft_adapter::{APPS, App};
use minisign::{KeyPair, PublicKey, SecretKey, SecretKeyBox};
use module_manager::{Catalog, Inputs, Manifest, Repository, package, platform};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn manifest(
    app: App,
    revision: u32,
    folder: &Path,
    bin: &Path,
    base: Option<&str>,
) -> Result<Manifest> {
    let mut manifest = Manifest::pinned(app, revision);
    let file = format!("{}-{}-{}.tar.zst", app.id(), manifest.version, platform());
    let address = base.map_or_else(
        || file.clone(),
        |prefix| format!("{}/{file}", prefix.trim_end_matches('/')),
    );
    let cli = bin.join(app.executable(true));
    let desktop = bin.join(app.executable(false));
    let upstream = root().join("third_party").join(app.slug());
    ensure!(
        cli.is_file() && desktop.is_file(),
        "Build both binaries for {app:?} before packaging."
    );
    for exe in [&cli, &desktop] {
        module_manager::verify_executable(exe, &platform())
            .with_context(|| format!("Wrong native build for {}", exe.display()))?;
    }
    let asset = package(
        &manifest,
        Inputs {
            cli: &cli,
            desktop: &desktop,
            upstream: &upstream,
        },
        &folder.join(&file),
        address,
    )?;
    println!("{file} · {} bytes · {}", asset.size, asset.sha256);
    manifest.artifacts.insert(platform(), asset);
    Ok(manifest)
}
pub fn write_catalog(dir: &Path, catalog: &Catalog, keys: &KeyPair) -> Result<()> {
    catalog.validate()?;
    let bytes = serde_json::to_vec_pretty(catalog)?;
    let signature = minisign::sign(
        Some(&keys.pk),
        &keys.sk,
        bytes.as_slice(),
        Some(&format!("revision:{}", catalog.revision)),
        None,
    )?;
    project::atomic_write(&dir.join("index.json"), &bytes)?;
    project::atomic_write(&dir.join("index.json.minisig"), &signature.to_bytes())?;
    let key = keys.pk.to_base64();
    project::atomic_write(&dir.join("index.pub"), format!("{key}\n").as_bytes())?;
    let verified = Repository::local(&dir.canonicalize()?.join("index.json"), &key)?.fetch()?;
    ensure!(
        verified.modules == catalog.modules
            && catalog.revision == verified.revision
            && verified.shell == catalog.shell,
        "Catalog failed verification."
    );
    Ok(())
}
pub fn publisher_key() -> Result<KeyPair> {
    let private = std::env::var("INDEX_SIGNING_KEY")
        .context("Provide the unencrypted minisign key through the release secret store.")?;
    let boxed = SecretKeyBox::from_string(&private)
        .map_err(|_| anyhow::anyhow!("Invalid signing key format."))?;
    let sk = SecretKey::from_unencrypted_box(boxed)
        .map_err(|_| anyhow::anyhow!("Check the release signing key."))?;
    let pk = PublicKey::from_secret_key(&sk)?;
    Ok(KeyPair { pk, sk })
}
pub fn local_feed(folder: PathBuf, initialize: bool) -> Result<()> {
    let pubfile = root().join("modules/index.pub");
    let original = fs::read_to_string(&pubfile).unwrap_or_default();
    let keys = if initialize {
        ensure!(
            original.trim().is_empty(),
            "The shell already trusts a publisher. Choose a separate output folder and use your signing key."
        );
        KeyPair::generate_unencrypted_keypair()?
    } else {
        publisher_key()?
    };
    fs::create_dir_all(&folder)?;
    build_feed(&folder, &keys)?;
    if initialize {
        for name in ["index.json", "index.json.minisig", "index.pub"] {
            project::atomic_write(
                &root().join("modules").join(name),
                &fs::read(folder.join(name))?,
            )?;
        }
    }
    Ok(())
}

/// The private key exists only during construction. A dedicated key is
/// compiled into the consuming shell, never imported from a running app.
pub fn offline_snapshot(dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    ensure!(
        fs::read_dir(dest)?.next().is_none(),
        "Choose an empty folder for the offline snapshot."
    );
    build_feed(dest, &KeyPair::generate_unencrypted_keypair()?)
}

fn build_feed(folder: &Path, keys: &KeyPair) -> Result<()> {
    let folder = folder.canonicalize()?;
    let mut modules = vec![];
    for app in APPS {
        let m = manifest(
            app,
            module_manager::pins().bundle_revision,
            &folder,
            &root().join("third_party/bin"),
            None,
        )?;
        let sub = folder.join(app.id());
        fs::create_dir_all(&sub)?;
        project::atomic_write(
            &sub.join("module.toml"),
            toml::to_string_pretty(&m)?.as_bytes(),
        )?;
        modules.push(m);
    }
    let catalog = Catalog {
        schema: 1,
        revision: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        modules,
        shell: None,
    };
    write_catalog(&folder, &catalog, keys)?;
    println!(
        "Verified {} signed releases in {}",
        catalog.modules.len(),
        folder.display()
    );
    Ok(())
}

#[test]
fn an_offline_snapshot_cannot_replace_an_existing_publisher() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let key = temp.path().join("index.pub");
    fs::write(&key, b"existing publisher")?;
    assert!(offline_snapshot(temp.path()).is_err());
    assert_eq!(fs::read(key)?, b"existing publisher");
    assert_eq!(fs::read_dir(temp.path())?.count(), 1);
    Ok(())
}
