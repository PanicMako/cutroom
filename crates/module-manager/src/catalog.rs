use crate::{App, Error, Result, pins};
use minisign_verify::{PublicKey, Signature};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::Read,
    path::Path,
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
                .map(|os| (os.into(), 1))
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
    pub fn compatible(&self, shell: &Version, target: &str) -> Result<&Artifact> {
        if !self.shell_api.matches(shell) {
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
        choices.retain(|m| m.shell_api.matches(shell));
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
    pub fn configured() -> Result<Self> {
        let key = Self::trusted_key();
        if let Ok(address) = std::env::var("CUTROOM_INDEX_URL") {
            return Self::new(&address, key);
        }
        if let Some(address) = option_env!("CUTROOM_INDEX_URL") {
            return Self::new(address, key);
        }
        if let Some(directory) = project::resources() {
            return Self::local(&directory.join("catalog/index.json"), key);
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
    pub fn trusted_key() -> &'static str {
        option_env!("CUTROOM_INDEX_PUBLIC_KEY")
            .unwrap_or(include_str!("../../../modules/index.pub"))
    }
    fn read(&self, url: &Url) -> Result<Box<dyn Read>> {
        if !permitted(url) {
            return Err(Error::Network);
        }
        if url.scheme() == "file" {
            if self.url.scheme() != "file" {
                return Err(Error::Network);
            }
            let directory = self
                .url
                .to_file_path()
                .map_err(|_| Error::Network)?
                .parent()
                .ok_or(Error::Network)?
                .canonicalize()?;
            let path = url
                .to_file_path()
                .map_err(|_| Error::Network)?
                .canonicalize()?;
            if !path.starts_with(directory) {
                return Err(Error::Network);
            }
            return Ok(Box::new(File::open(path)?));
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
    fn bytes(&self, url: &Url, limit: u64) -> Result<Vec<u8>> {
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
