use crate::{App, Error, Result, pins};
use minisign_verify::{PublicKey, Signature};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;

pub const TARGETS: [&str; 6] = [
    "macos-aarch64",
    "macos-x86_64",
    "windows-x86_64",
    "windows-aarch64",
    "linux-x86_64",
    "linux-aarch64",
];
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}
pub fn build_version(app: App, revision: u32) -> Version {
    format!(
        "{}+cutroom.{revision}",
        pins().modules[app.id()].tag.trim_start_matches('v')
    )
    .parse()
    .expect("source pin is a version")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub repo: String,
    pub tag: String,
    pub commit: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: App,
    pub display_name: String,
    pub upstream: Origin,
    pub version: Version,
    pub shell_api: VersionReq,
    pub icon: String,
    pub embed_tiers: BTreeMap<String, u8>,
    pub intents: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub artifacts: BTreeMap<String, Artifact>,
}
impl Manifest {
    pub fn pinned(app: App, revision: u32) -> Self {
        let release = &pins().modules[app.id()];
        Self {
            id: app,
            display_name: format!("{app:?}"),
            upstream: Origin {
                repo: release.repo.clone(),
                tag: release.tag.clone(),
                commit: release.commit.clone(),
            },
            version: build_version(app, revision),
            shell_api: ">=0.1, <0.2".parse().unwrap(),
            icon: format!("icons/{}.svg", app.id()),
            embed_tiers: ["macos", "windows", "linux"]
                .map(|os| (os.into(), 3))
                .into_iter()
                .collect(),
            intents: app.intents(true).into_iter().map(str::to_owned).collect(),
            artifacts: Default::default(),
        }
    }
    pub fn metadata(&self) -> Self {
        let mut m = self.clone();
        m.artifacts.clear();
        m
    }
    pub(crate) fn supports_pane(&self, shell: &Version, target: &str) -> bool {
        self.shell_api.matches(shell)
            && target
                .split_once('-')
                .is_some_and(|(os, _)| self.embed_tiers.get(os) == Some(&3))
    }
    pub fn compatible(&self, shell: &Version, target: &str) -> Result<&Artifact> {
        if !self.supports_pane(shell, target) {
            return Err(Error::Incompatible);
        }
        self.artifacts.get(target).ok_or(Error::Target)
    }
    pub(crate) fn validate(&self) -> Result<()> {
        let o = &self.upstream;
        let mut base = self.version.clone();
        base.build = semver::BuildMetadata::EMPTY;
        let legal = o.repo == format!("storytold/{}", self.id.slug())
            && o.tag == format!("v{base}")
            && o.commit.len() == 40
            && o.commit.bytes().all(|b| b.is_ascii_hexdigit())
            && self.version.to_string().len() <= 100
            && self.display_name == format!("{:?}", self.id)
            && self.icon == format!("icons/{}.svg", self.id.id())
            && !self.intents.is_empty()
            && ["macos", "windows", "linux"]
                .into_iter()
                .all(|os| matches!(self.embed_tiers.get(os), Some(1..=3)))
            && self.artifacts.iter().all(|(target, art)| {
                TARGETS.contains(&target.as_str())
                    && (1..=4 * 1024 * 1024 * 1024u64).contains(&art.size)
                    && art.sha256.len() == 64
                    && art.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                    && !art.url.is_empty()
            });
        if legal { Ok(()) } else { Err(Error::Catalog) }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellRelease {
    pub version: Version,
    pub artifacts: BTreeMap<String, BTreeMap<String, Artifact>>,
}

pub fn installer_formats(target: &str) -> &'static [&'static str] {
    match target.split_once('-').map(|p| p.0) {
        Some("macos") => &["dmg"],
        Some("windows") => &["msi"],
        Some("linux") => &["AppImage", "deb", "flatpak", "json"],
        _ => &[],
    }
}
impl ShellRelease {
    fn validate(&self) -> Result<()> {
        if self.artifacts.len() != TARGETS.len() || self.version.to_string().len() > 80 {
            return Err(Error::Catalog);
        }
        for target in TARGETS {
            let files = self.artifacts.get(target).ok_or(Error::Catalog)?;
            let formats = installer_formats(target);
            if files.len() != formats.len() {
                return Err(Error::Catalog);
            }
            for &format in formats {
                let file = files.get(format).ok_or(Error::Catalog)?;
                if !(1..=2 * 1024 * 1024 * 1024u64).contains(&file.size)
                    || file.sha256.len() != 64
                    || !file.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                    || !Url::parse(&file.url).is_ok_and(|url| {
                        url.scheme() == "https"
                            && permitted(&url)
                            && url.path().ends_with(&format!("-{target}.{format}"))
                    })
                {
                    return Err(Error::Catalog);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub schema: u32,
    pub revision: u64,
    pub modules: Vec<Manifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<ShellRelease>,
}
impl Catalog {
    pub fn validate(&self) -> Result<()> {
        let mut seen = HashSet::new();
        if self.schema != 1 || self.revision == 0 || self.modules.is_empty() {
            return Err(Error::Catalog);
        }
        if let Some(shell) = &self.shell {
            shell.validate()?;
        }
        for module in &self.modules {
            module.validate()?;
            if module.artifacts.is_empty() || !seen.insert((module.id, &module.version)) {
                return Err(Error::Catalog);
            }
        }
        Ok(())
    }
    pub fn select(
        &self,
        app: App,
        exact: Option<&Version>,
        shell: &Version,
        target: &str,
    ) -> Result<&Manifest> {
        let mut choices = self
            .modules
            .iter()
            .filter(|m| m.id == app && exact.is_none_or(|v| *v == m.version))
            .collect::<Vec<_>>();
        if choices.is_empty() {
            return Err(Error::Missing);
        }
        choices.retain(|m| m.supports_pane(shell, target));
        if choices.is_empty() {
            return Err(Error::Incompatible);
        }
        choices
            .into_iter()
            .filter(|m| m.artifacts.contains_key(target))
            .max_by_key(|m| &m.version)
            .ok_or(Error::Target)
    }
}

#[derive(Clone)]
pub struct Repository {
    url: Url,
    key: PublicKey,
    pub(crate) publisher: String,
}
impl Repository {
    pub fn is_offline(&self) -> bool {
        self.url.scheme() == "file"
    }
    pub fn new(address: &str, key: &str) -> Result<Self> {
        let url = Url::parse(address).map_err(|_| Error::Network)?;
        // Compare publishers by the key itself. Neither changing mirrors nor
        // rewriting an untrusted comment may reset the anti-replay counter.
        let encoded = key.trim();
        let encoded = encoded.lines().nth(1).unwrap_or(encoded).trim();
        let key = PublicKey::from_base64(encoded).map_err(|_| Error::Signature)?;
        if !permitted(&url) || url.query().is_some() || url.fragment().is_some() {
            return Err(Error::Network);
        }
        Ok(Self {
            url,
            key,
            publisher: hex::encode(Sha256::digest(encoded)),
        })
    }
    pub fn local(index: &Path, key: &str) -> Result<Self> {
        let url = Url::from_file_path(index).map_err(|_| Error::Network)?;
        Self::new(url.as_str(), key)
    }
    /// A no-op release decision must authenticate both catalogs against the
    /// configured publisher. The public one must be the HTTPS subset of the
    /// complete one, including the same revision and shell installer records.
    pub fn verified_channel(folder: &Path, trusted: &str) -> Result<Catalog> {
        let folder = folder.canonicalize()?;
        let read = |dir: &Path| -> Result<Catalog> {
            if std::fs::read_to_string(dir.join("index.pub"))?.trim() != trusted.trim() {
                return Err(Error::Signature);
            }
            Self::local(&dir.join("index.json"), trusted)?.fetch()
        };
        let source = read(&folder)?;
        let public = read(&folder.join("public"))?;
        let expected = source
            .modules
            .iter()
            .filter(|m| m.artifacts.values().all(|a| a.url.starts_with("https://")));
        if source.revision != public.revision
            || source.shell != public.shell
            || !expected.eq(public.modules.iter())
        {
            return Err(Error::Catalog);
        }
        Ok(source)
    }

    pub fn configured() -> Result<Self> {
        let key = Self::trusted_key();
        if let Ok(address) = std::env::var("CUTROOM_INDEX_URL") {
            return Self::new(&address, key);
        }
        if let Some(address) = option_env!("CUTROOM_INDEX_URL") {
            return Self::new(address, key);
        }
        if let Some(directory) = project::resources() {
            let home = crate::ModuleHome::standard();
            let location = Self::local_source(directory, &home.root, key);
            return Self::local(&location, key);
        }
        let bundle = std::env::current_exe()?
            .parent()
            .ok_or(Error::Network)?
            .join("catalog/index.json");
        if bundle.is_file() {
            return Self::local(&bundle, key);
        }
        Self::local(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist/modules/index.json"),
            key,
        )
    }
    pub(crate) fn selection(root: &Path, key: &str) -> PathBuf {
        let id = hex::encode(Sha256::digest(key.trim()));
        root.join(format!("editor-source-{id}.json"))
    }
    pub(crate) fn local_source(resources: &Path, root: &Path, key: &str) -> PathBuf {
        Self::local_source_with_launcher(resources, root, key, || {
            #[cfg(target_os = "linux")]
            return crate::self_update::appimage_directory();
            #[cfg(not(target_os = "linux"))]
            None
        })
    }

    fn local_source_with_launcher(
        resources: &Path,
        root: &Path,
        key: &str,
        launcher: impl FnOnce() -> Option<PathBuf>,
    ) -> PathBuf {
        let included = resources.join("catalog/index.json");
        if included.is_file() {
            return included;
        }
        if let Ok(data) = std::fs::read(Self::selection(root, key))
            && let Ok(folder) = serde_json::from_slice::<PathBuf>(&data)
            && folder.is_absolute()
            && folder.join("index.json").is_file()
        {
            return folder.join("index.json");
        }
        // A local slim build can ship the archives separately. A copied app
        // may reconnect this folder in Updates. Never trust the folder's key.
        let portable = launcher();
        let sibling = portable.as_deref().or_else(|| {
            resources
                .ancestors()
                .nth(if cfg!(target_os = "macos") { 3 } else { 2 })
        });
        if let Some(folder) = sibling {
            let nearby = folder
                .join(format!("{} Editors", project::BRAND.name))
                .join("index.json");
            if nearby.is_file() {
                return nearby;
            }
        }
        included
    }
    pub fn trusted_key() -> &'static str {
        option_env!("CUTROOM_INDEX_PUBLIC_KEY")
            .unwrap_or(include_str!("../../../modules/index.pub"))
    }
    pub(crate) fn read(&self, url: &Url) -> Result<Box<dyn Read>> {
        if !permitted(url) {
            return Err(Error::Network);
        }
        if url.scheme() == "file" {
            if self.url.scheme() != "file" {
                return Err(Error::Network);
            }
            let local = |error: std::io::Error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    Error::OfflineSource
                } else {
                    Error::Storage
                }
            };
            let directory = self
                .url
                .to_file_path()
                .map_err(|_| Error::Network)?
                .parent()
                .ok_or(Error::Network)?
                .canonicalize()
                .map_err(local)?;
            let path = url
                .to_file_path()
                .map_err(|_| Error::Network)?
                .canonicalize()
                .map_err(local)?;
            if !path.starts_with(directory) {
                return Err(Error::Network);
            }
            return Ok(Box::new(File::open(path).map_err(local)?));
        }
        let https = url.scheme() == "https";
        if !https && self.url.scheme() != "http" {
            return Err(Error::Network);
        }
        let mut config = ureq::Agent::config_builder()
            .https_only(https)
            .max_redirects(if https { 5 } else { 0 })
            .timeout_global(Some(Duration::from_secs(300)));
        if !https {
            config = config.proxy(None);
        }
        let client: ureq::Agent = config.build().into();
        let response = client
            .get(url.as_str())
            .call()
            .map_err(|_| Error::Network)?;
        if !response.status().is_success() {
            return Err(Error::Network);
        }
        Ok(Box::new(response.into_body().into_reader()))
    }
    pub(crate) fn stream(&self, artifact: &Artifact) -> Result<Box<dyn Read>> {
        self.read(&self.url.join(&artifact.url).map_err(|_| Error::Network)?)
    }
    pub(crate) fn bytes(&self, url: &Url, limit: u64) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        self.read(url)?
            .take(limit + 1)
            .read_to_end(&mut buf)
            .map_err(|_| Error::Network)?;
        if buf.len() as u64 > limit {
            return Err(Error::Catalog);
        }
        Ok(buf)
    }
    pub fn fetch(&self) -> Result<Catalog> {
        let data = self.bytes(&self.url, 8 * 1024 * 1024)?;
        let signature = Url::parse(&format!("{}.minisig", self.url)).map_err(|_| Error::Network)?;
        let bytes = self.bytes(&signature, 64 * 1024)?;
        let signature =
            Signature::decode(std::str::from_utf8(&bytes).map_err(|_| Error::Signature)?)
                .map_err(|_| Error::Signature)?;
        self.key
            .verify(&data, &signature, false)
            .map_err(|_| Error::Signature)?;
        let catalog: Catalog = serde_json::from_slice(&data).map_err(|_| Error::Catalog)?;
        catalog.validate()?;
        Ok(catalog)
    }
}
fn permitted(url: &Url) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.scheme() {
        "https" => url.host().is_some(),
        "http" => {
            matches!(url.host(),Some(url::Host::Ipv4(ip)) if ip.is_loopback())
                || matches!(url.host(),Some(url::Host::Ipv6(ip)) if ip.is_loopback())
        }
        "file" => url.host().is_none(),
        _ => false,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_in_catalog_is_signed_and_covers_all_editors() -> anyhow::Result<()> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../modules/index.json");
        let repository = Repository::local(&path, include_str!("../../../modules/index.pub"))?;
        let catalog = repository.fetch()?;
        for app in craft_adapter::APPS {
            let m = catalog
                .modules
                .iter()
                .filter(|m| m.id == app)
                .max_by_key(|m| &m.version)
                .ok_or(Error::Missing)?;
            assert_eq!(m.upstream, Manifest::pinned(app, 1).upstream);
            assert!(!m.artifacts.is_empty());
        }
        Ok(())
    }
    #[test]
    fn permits_only_local_plaintext_and_safe_https() {
        for (source, valid) in [
            ("http://127.0.0.1:8/index.json", true),
            ("http://[::1]/index.json", true),
            ("https://example.org/feed.json", true),
            ("http://example.com/index.json", false),
            ("http://127.0.0.1.example.org/", false),
            ("https://name@example.org/", false),
        ] {
            assert_eq!(permitted(&Url::parse(source).unwrap()), valid);
        }
    }
    #[test]
    fn an_older_floating_window_catalog_is_readable_but_cannot_be_installed() {
        let app = App::Video;
        let target = "macos-aarch64";
        let shell = Version::new(0, 1, 0);
        let mut old = Manifest::pinned(app, 1);
        old.embed_tiers.insert("macos".to_owned(), 1);
        old.artifacts.insert(
            target.to_owned(),
            Artifact {
                url: "old.tar.zst".into(),
                size: 1024,
                sha256: "0".repeat(64),
            },
        );
        let catalog = Catalog {
            schema: 1,
            revision: 1,
            modules: vec![old.clone()],
            shell: None,
        };
        catalog.validate().unwrap();
        assert_eq!(old.compatible(&shell, target), Err(Error::Incompatible));
        assert_eq!(
            catalog.select(app, None, &shell, target),
            Err(Error::Incompatible)
        );
    }
    #[test]
    fn semantic_versions_and_compatible_targets_take_precedence() {
        let app = App::Video;
        let mut catalog = Catalog {
            schema: 1,
            revision: 1,
            modules: vec![],
            shell: None,
        };
        for rev in [1, 2, 10, 11, 12] {
            let mut m = Manifest::pinned(app, rev);
            if rev == 12 {
                m.shell_api = ">=1".parse().unwrap();
            }
            m.artifacts.insert(
                if rev == 11 {
                    "linux-x86_64".into()
                } else {
                    "windows-aarch64".into()
                },
                Artifact {
                    url: "build.tar.zst".into(),
                    size: 50,
                    sha256: "a".repeat(64),
                },
            );
            catalog.modules.push(m);
        }
        catalog.validate().unwrap();
        let resolve = |v: Option<&Version>| {
            catalog
                .select(app, v, &Version::new(0, 1, 0), "windows-aarch64")
                .map(|m| m.version.clone())
        };
        assert_eq!(resolve(None), Ok(build_version(app, 10)));
        assert_eq!(resolve(Some(&build_version(app, 11))), Err(Error::Target));
        assert_eq!(
            resolve(Some(&build_version(app, 12))),
            Err(Error::Incompatible)
        );
        catalog.modules.push(catalog.modules[0].clone());
        assert_eq!(catalog.validate(), Err(Error::Catalog));
    }
}

#[cfg(test)]
#[test]
fn both_channel_catalogs_must_be_signed_by_the_same_publisher_and_agree() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let public = root.join("public");
    std::fs::create_dir(&public)?;
    let keys = minisign::KeyPair::generate_unencrypted_keypair()?;
    let key = keys.pk.to_base64();
    let mut m = Manifest::pinned(App::Photo, 3);
    m.artifacts.insert(
        platform(),
        Artifact {
            url: "https://example.com/photo.tar.zst".into(),
            size: 800,
            sha256: "4".repeat(64),
        },
    );
    let mut feed = Catalog {
        schema: 1,
        revision: 5,
        modules: vec![m],
        shell: None,
    };
    let write = |dir: &Path, catalog: &Catalog| -> anyhow::Result<()> {
        let data = serde_json::to_vec(catalog)?;
        let signature = minisign::sign(Some(&keys.pk), &keys.sk, data.as_slice(), None, None)?;
        std::fs::write(dir.join("index.pub"), &key)?;
        std::fs::write(dir.join("index.json"), data)?;
        std::fs::write(dir.join("index.json.minisig"), signature.to_bytes())?;
        Ok(())
    };
    write(root, &feed)?;
    write(&public, &feed)?;
    assert_eq!(Repository::verified_channel(root, &key)?.revision, 5);
    assert!(matches!(
        Repository::verified_channel(root, "wrong"),
        Err(Error::Signature)
    ));
    std::fs::write(public.join("index.json"), b"altered")?;
    assert!(matches!(
        Repository::verified_channel(root, &key),
        Err(Error::Signature)
    ));
    feed.revision = 4;
    write(&public, &feed)?;
    assert!(matches!(
        Repository::verified_channel(root, &key),
        Err(Error::Catalog)
    ));
    feed.revision = 5;
    feed.modules[0].artifacts.get_mut(&platform()).unwrap().size += 1;
    write(&public, &feed)?;
    assert!(matches!(
        Repository::verified_channel(root, &key),
        Err(Error::Catalog)
    ));
    Ok(())
}

#[cfg(test)]
#[test]
fn portable_catalog_follows_the_launcher_and_keeps_the_compiled_trust_root() -> anyhow::Result<()> {
    use std::fs;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let profile = root.join("profile");
    let resources = root.join("mount/usr/lib/cutroom/Resources");
    let launcher = root.join("Downloads/Portable apps");
    let sibling = launcher.join(format!("{} Editors", project::BRAND.name));
    let saved = root.join("External drive");
    let key = minisign::KeyPair::generate_unencrypted_keypair()?
        .pk
        .to_base64();
    let other = minisign::KeyPair::generate_unencrypted_keypair()?;
    fs::create_dir_all(&sibling)?;
    fs::write(sibling.join("index.pub"), other.pk.to_base64())?;
    let data = b"{}";
    fs::write(sibling.join("index.json"), data)?;
    let signature = minisign::sign(Some(&other.pk), &other.sk, data.as_slice(), None, None)?;
    fs::write(sibling.join("index.json.minisig"), signature.to_bytes())?;
    let locate = || {
        Repository::local_source_with_launcher(&resources, &profile, &key, || {
            Some(launcher.clone())
        })
    };
    assert_eq!(locate(), sibling.join("index.json"));
    assert!(matches!(
        Repository::local(&locate(), &key)?.fetch(),
        Err(Error::Signature)
    ));
    assert_eq!(
        Repository::local_source_with_launcher(&resources, &profile, &key, || None),
        resources.join("catalog/index.json")
    );
    fs::create_dir_all(&profile)?;
    fs::create_dir_all(&saved)?;
    fs::write(saved.join("index.json"), data)?;
    project::save_json(&Repository::selection(&profile, &key), &saved)?;
    assert_eq!(locate(), saved.join("index.json"));
    fs::remove_file(saved.join("index.json"))?;
    assert_eq!(locate(), sibling.join("index.json"));
    fs::create_dir_all(resources.join("catalog"))?;
    fs::write(resources.join("catalog/index.json"), data)?;
    assert_eq!(locate(), resources.join("catalog/index.json"));
    Ok(())
}

#[cfg(test)]
#[test]
fn a_moved_offline_catalog_reports_how_to_reconnect_it() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let key = minisign::KeyPair::generate_unencrypted_keypair()?.pk;
    let repo = Repository::local(&dir.path().join("missing/index.json"), &key.to_base64())?;
    assert!(matches!(repo.fetch(), Err(Error::OfflineSource)));
    Ok(())
}
