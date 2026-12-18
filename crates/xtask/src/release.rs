//! The publisher reads data from build jobs, never executes their programs.
//! Validate a complete native matrix before producing any signed catalog.
use crate::{bundle, root};
use anyhow::{Context, Result, ensure};
use craft_adapter::{APPS, App};
use minisign::KeyPair;
use module_manager::{
    Artifact, Catalog, Manifest, Repository, ShellRelease, TARGETS, installer_formats,
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(clap::Args)]
pub struct Options {
    /// Omit for a shell release with both default modules.
    #[arg(long)]
    module: Option<String>,
    /// Publish all six editor matrices together, using a unique Actions run.
    #[arg(long, conflicts_with = "module")]
    weekly: Option<String>,
    /// Previously published signed catalog from the protected channel branch.
    #[arg(long)]
    previous: Option<PathBuf>,
    #[arg(long)]
    repo: String,
    #[arg(long)]
    tag: String,
    #[arg(long, default_value = "dist/artifacts")]
    assets: PathBuf,
    #[arg(long, default_value = "dist/next")]
    out: PathBuf,
}

struct Incoming<'a> {
    base: String,
    assets: &'a Path,
    files: Vec<String>,
}

impl Incoming<'_> {
    fn artifact(&mut self, name: String) -> Result<Artifact> {
        let path = self.assets.join(&name);
        let meta = path
            .symlink_metadata()
            .with_context(|| format!("Missing build for {name}"))?;
        ensure!(
            meta.file_type().is_file() && (1..=2 * 1024 * 1024 * 1024u64).contains(&meta.len()),
            "Unexpected release file for {name}."
        );
        let file = Artifact {
            url: format!("{}/{name}", self.base),
            size: meta.len(),
            sha256: media_brain::hash(&path)?,
        };
        self.files.push(name);
        Ok(file)
    }

    fn editor(&mut self, app: App) -> Result<Manifest> {
        let mut m = Manifest::pinned(app, module_manager::pins().bundle_revision);
        let id = app.id();
        let version = m.version.to_string().replace('+', "_");
        for target in TARGETS {
            let file = self.assets.join(format!("{id}-{target}.json"));
            let info = file.symlink_metadata()?;
            ensure!(
                info.is_file() && info.len() < 512 * 1024,
                "Invalid manifest."
            );
            let part: Manifest = serde_json::from_reader(File::open(file)?)?;
            ensure!(
                part.metadata() == m.metadata() && part.artifacts.len() == 1,
                "Unexpected {id} metadata for {target}."
            );
            let asset = part
                .artifacts
                .get(target)
                .context("Manifest has the wrong target")?;
            let name = format!("{id}-{version}-{target}.tar.zst");
            ensure!(asset.url == name, "Unexpected {id} release filename.");
            let actual = self.artifact(name)?;
            ensure!(
                actual.size == asset.size && actual.sha256 == asset.sha256,
                "Corrupted {id} release for {target}."
            );
            module_manager::verify_payload(
                File::open(self.assets.join(&asset.url))?,
                &part,
                target,
            )
            .with_context(|| format!("Invalid archive contents for {id} on {target}"))?;
            m.artifacts.insert(target.into(), actual);
        }
        Ok(m)
    }

    fn shell(&mut self) -> Result<ShellRelease> {
        let name = project::BRAND.name.replace(' ', "-");
        ensure!(
            name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "Invalid installer name."
        );
        let version = env!("CARGO_PKG_VERSION");
        let mut artifacts = BTreeMap::new();
        for target in TARGETS {
            let mut formats = BTreeMap::new();
            for &format in installer_formats(target) {
                let file = self.artifact(format!("{name}-{version}-{target}.{format}"))?;
                formats.insert(format.to_owned(), file);
            }
            // The guided Windows download wraps the exact MSI. Require and
            // sign both files, but keep the update protocol MSI-only.
            if target.starts_with("windows-") {
                let setup = format!("{name}-{version}-{target}.exe");
                self.artifact(setup.clone())?;
                module_manager::verify_executable(&self.assets.join(&setup), target)
                    .with_context(|| format!("Wrong Windows setup architecture for {target}"))?;
            }
            artifacts.insert(target.to_owned(), formats);
        }
        Ok(ShellRelease {
            version: version.parse()?,
            artifacts,
        })
    }
}

fn public(m: &Manifest) -> bool {
    m.artifacts.values().all(|a| a.url.starts_with("https://"))
}

fn batch_tag(run: &str) -> Result<String> {
    ensure!(
        run.split_once('-')
            .is_some_and(|(id, attempt)| [id, attempt]
                .into_iter()
                .all(|s| !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()))),
        "Expected a run number and attempt."
    );
    let digest = media_brain::hash(&root().join("modules/index.toml"))?;
    Ok(format!("editors-{}-{run}", &digest[..16]))
}

fn prepare(
    opts: &Options,
    mut catalog: Catalog,
    now: u64,
) -> Result<(Catalog, Catalog, Vec<String>)> {
    let repo = &opts.repo;
    let parts = repo.split('/').collect::<Vec<_>>();
    ensure!(
        parts.len() == 2
            && parts.iter().all(|s| !matches!(*s, "" | "." | "..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))),
        "Expected a GitHub owner and repository."
    );
    let (tag, apps) = if let Some(run) = &opts.weekly {
        (batch_tag(run)?, APPS.to_vec())
    } else if let Some(name) = &opts.module {
        let app = *APPS
            .iter()
            .find(|a| a.id() == name)
            .context("Unknown module")?;
        let pins = module_manager::pins();
        let tag = &pins.modules[app.id()].tag;
        (
            format!("module-{name}-{tag}-cutroom.{}", pins.bundle_revision),
            vec![app],
        )
    } else {
        (
            format!("shell-v{}", env!("CARGO_PKG_VERSION")),
            vec![App::Video, App::Motion],
        )
    };
    ensure!(
        tag == opts.tag,
        "The release tag must match the pinned version."
    );
    let mut incoming = Incoming {
        base: format!("https://github.com/{repo}/releases/download/{tag}"),
        assets: &opts.assets,
        files: Vec::new(),
    };
    if opts.module.is_none() && opts.weekly.is_none() {
        let next = incoming.shell()?;
        ensure!(
            catalog
                .shell
                .as_ref()
                .is_none_or(|s| s.version < next.version),
            "A shell release must advance the version."
        );
        catalog.shell = Some(next);
    }
    for app in apps {
        let editor = incoming.editor(app)?;
        let latest = catalog
            .modules
            .iter()
            .filter(|m| m.id == app)
            .max_by_key(|m| &m.version);
        if let Some(prior) = latest {
            ensure!(
                prior.version <= editor.version,
                "The catalog already has a newer editor."
            );
            if editor.version == prior.version && public(prior) {
                ensure!(
                    opts.module.is_none()
                        && editor.metadata() == prior.metadata()
                        && prior.artifacts.len() == TARGETS.len(),
                    "The published module version is immutable."
                );
                // A later shell can include this same pinned version. Keep
                // existing public artifact URLs and their original digests.
                continue;
            }
        }
        catalog
            .modules
            .retain(|m| m.id != app || (public(m) && m.version != editor.version));
        catalog.modules.push(editor);
    }
    catalog.revision = now.max(
        catalog
            .revision
            .checked_add(1)
            .context("Revision overflow")?,
    );
    catalog.validate()?;
    for app in APPS {
        let latest = catalog
            .modules
            .iter()
            .filter(|m| m.id == app)
            .max_by_key(|m| &m.version)
            .context("Missing source pin")?;
        ensure!(
            latest.upstream == Manifest::pinned(app, 1).upstream,
            "The source locks and candidate catalog disagree."
        );
        if opts.weekly.is_some() {
            ensure!(
                public(latest) && latest.artifacts.len() == TARGETS.len(),
                "The weekly catalog must have every editor on all six targets."
            );
        }
    }
    // The local development snapshot uses relative archive names. Never
    // advertise these files to users of the HTTPS store.
    let mut feed = catalog.clone();
    feed.modules.retain(public);
    feed.validate()?;
    Ok((catalog, feed, incoming.files))
}

fn sign(opts: &Options, prior: Catalog, keys: &KeyPair) -> Result<()> {
    let (catalog, feed, files) = prepare(
        opts,
        prior,
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
    )?;
    fs::create_dir_all(&opts.out)?;
    ensure!(
        fs::read_dir(&opts.out)?.next().is_none(),
        "Choose a fresh release output directory."
    );
    let public = opts.out.join("public");
    let signatures = opts.out.join("signatures");
    fs::create_dir(&public)?;
    fs::create_dir(&signatures)?;
    for name in &files {
        let path = opts.assets.join(name);
        let sig = minisign::sign(
            Some(&keys.pk),
            &keys.sk,
            File::open(&path)?,
            Some(&format!("file:{name}")),
            None,
        )?;
        minisign::verify(&keys.pk, &sig, File::open(path)?, true, false, false)?;
        project::atomic_write(&signatures.join(format!("{name}.minisig")), &sig.to_bytes())?;
    }
    bundle::write_catalog(&opts.out, &catalog, keys)?;
    bundle::write_catalog(&public, &feed, keys)?;
    // This is the final marker consumed by the publishing step.
    project::save_json(&opts.out.join("upload.json"), &files)?;
    println!(
        "Verified {} artifacts and {} public module releases at revision {}.",
        files.len(),
        feed.modules.len(),
        feed.revision
    );
    Ok(())
}

pub fn run(opts: Options) -> Result<()> {
    let dir = opts
        .previous
        .clone()
        .unwrap_or_else(|| root().join("modules"));
    let original = fs::read_to_string(dir.join("index.pub"))?;
    let keys = bundle::publisher_key()?;
    let key = keys.pk.to_base64();
    let expected = std::env::var("CUTROOM_INDEX_PUBLIC_KEY")
        .context("Configure the public key used by release builds.")?;
    let prior = if opts.previous.is_some() {
        Repository::verified_channel(&dir, &expected)?
    } else {
        Repository::local(&dir.canonicalize()?.join("index.json"), &original)?.fetch()?
    };
    ensure!(
        key == expected.trim(),
        "The private key does not match the distributed public key."
    );
    ensure!(
        original.trim() == key
            || (opts.previous.is_none()
                && prior.shell.is_none()
                && !prior.modules.iter().any(public)),
        "Rotate an established signing key in a separate, reviewed migration."
    );
    sign(&opts, prior, &keys)
}

#[cfg(test)]
mod tests;
