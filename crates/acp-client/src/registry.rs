use crate::{KNOWN_AGENTS, launch_args};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read, Seek},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

pub const REGISTRY_URL: &str =
    "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub command: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
}
impl Agent {
    pub fn new(id: &str, name: &str, command: PathBuf, args: Vec<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            command,
            args,
        }
    }
}
#[derive(Debug, Deserialize)]
pub struct Registry {
    pub version: String,
    pub agents: Vec<Entry>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub distribution: Distribution,
}
#[derive(Default, Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Distribution {
    pub npx: Option<Package>,
    pub uvx: Option<Package>,
    pub binary: BTreeMap<String, Binary>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Package {
    pub package: String,
    #[serde(default)]
    pub args: Vec<String>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Binary {
    pub cmd: String,
    pub archive: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub args: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    pub id: String,
    pub cli: Option<PathBuf>,
    pub adapter: Option<Agent>,
}

pub fn data_dir() -> Result<PathBuf> {
    let dirs = directories::ProjectDirs::from("studio", "", &project::BRAND.name)
        .context("Choose a local data folder.")?;
    let path = dirs.data_local_dir().join("agents");
    fs::create_dir_all(&path)?;
    Ok(path)
}
pub fn platform() -> String {
    let os = match env::consts::OS {
        "macos" => "darwin",
        v => v,
    };
    format!("{os}-{}", env::consts::ARCH)
}
fn slug(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._+".contains(&b))
}
fn local(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|c| matches!(c, Component::CurDir | Component::Normal(_)))
}
fn fetch(url: &str, timeout: u64) -> Result<impl Read> {
    ensure!(
        url.starts_with("https://"),
        "Only secure agent downloads are allowed."
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout)))
        .build()
        .into();
    Ok(agent.get(url).call()?.into_body().into_reader())
}
impl Registry {
    pub fn load(folder: &Path) -> Result<Self> {
        fs::create_dir_all(folder)?;
        let path = folder.join("registry.json");
        let cached = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok());
        if path
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < Duration::from_secs(86400))
            && let Some(registry) = cached
        {
            return Ok(registry);
        }
        let fresh = (|| -> Result<Self> {
            let mut data = vec![];
            fetch(REGISTRY_URL, 15)?
                .take(8 * 1024 * 1024)
                .read_to_end(&mut data)?;
            let registry: Self = serde_json::from_slice(&data)?;
            ensure!(
                registry.version.starts_with("1.") && !registry.agents.is_empty(),
                "Refresh the agent list after updating the app."
            );
            project::atomic_write(&path, &data)?;
            Ok(registry)
        })();
        fresh.or_else(|err| cached.ok_or(err))
    }
    pub fn entry(&self, id: &str) -> Option<&Entry> {
        let key = match id {
            "codex" => "codex-acp",
            "claude" => "claude-acp",
            "qwen" => "qwen-code",
            v => v,
        };
        self.agents.iter().find(|a| a.id == key)
    }
}
fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if !path
            .metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
        {
            return false;
        }
    }
    path.is_file()
}
fn locate(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .filter(|p| p.is_absolute())
        .flat_map(|p| {
            let endings: &[&str] = if cfg!(windows) {
                &[".exe", ".cmd", ".bat", ""]
            } else {
                &[""]
            };
            endings
                .iter()
                .map(move |suffix| p.join(format!("{name}{suffix}")))
        })
        .find(|p| executable(p))
}
fn canonical_id(id: &str) -> &str {
    match id {
        "codex-acp" => "codex",
        "claude-acp" => "claude",
        "qwen-code" => "qwen",
        v => v,
    }
}
fn installed(folder: &Path, id: &str) -> Option<Agent> {
    if !slug(id) {
        return None;
    }
    let agent: Agent =
        serde_json::from_slice(&fs::read(folder.join(format!("{id}.json"))).ok()?).ok()?;
    (agent.id == id && executable(&agent.command)).then_some(agent)
}
pub fn discover_at(dirs: &[PathBuf], folder: &Path, extra: &[Agent]) -> Vec<Detected> {
    let mut found = vec![];
    for (id, adapter) in KNOWN_AGENTS {
        let cli = locate(id, dirs);
        let name = match id {
            "codex" => "Codex",
            "claude" => "Claude Code",
            "gemini" => "Gemini CLI",
            "opencode" => "OpenCode",
            _ => "Qwen Code",
        };
        let adapter = installed(folder, id).or_else(|| {
            locate(adapter, dirs).map(|path| {
                Agent::new(
                    id,
                    name,
                    path,
                    launch_args(adapter)
                        .unwrap()
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                )
            })
        });
        if cli.is_some() || adapter.is_some() {
            found.push(Detected {
                id: id.into(),
                cli,
                adapter,
            });
        }
    }
    if let Ok(files) = fs::read_dir(folder) {
        for item in files.flatten() {
            let path = item.path();
            if path.extension().is_some_and(|s| s == "json")
                && let Some(id) = path.file_stem().and_then(|s| s.to_str())
                && !found.iter().any(|e| e.id == id)
                && let Some(agent) = installed(folder, id)
            {
                found.push(Detected {
                    id: id.into(),
                    cli: None,
                    adapter: Some(agent),
                });
            }
        }
    }
    for a in extra {
        let mut a = a.clone();
        if !a.command.is_absolute()
            && let Some(path) = a.command.to_str().and_then(|p| locate(p, dirs))
        {
            a.command = path;
        }
        if executable(&a.command) {
            found.retain(|d| d.id != a.id);
            found.push(Detected {
                id: a.id.clone(),
                cli: None,
                adapter: Some(a),
            });
        }
    }
    found
}
pub fn discover() -> Result<Vec<Detected>> {
    let folder = data_dir()?;
    let extra: Vec<Agent> = fs::read(folder.join("custom.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    Ok(discover_at(
        &env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>(),
        &folder,
        &extra,
    ))
}
pub fn authenticated(agent: &Detected) -> Option<bool> {
    let mut cmd = Command::new(agent.cli.as_ref()?);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match agent.id.as_str() {
        "codex" => Some(cmd.args(["login", "status"]).status().ok()?.success()),
        "claude" => Some(cmd.args(["auth", "status"]).status().ok()?.success()),
        _ => None,
    }
}
pub fn resolve(id: &str) -> Result<Agent> {
    let detected = discover()?;
    let selected = if id == "auto" {
        detected
            .iter()
            .find(|a| authenticated(a) == Some(true))
            .or_else(|| {
                detected
                    .iter()
                    .find(|a| authenticated(a).is_none() && a.adapter.is_some())
            })
    } else {
        detected.iter().find(|a| a.id == id)
    };
    let selected = selected
        .context("No signed-in agent was found. Sign in with an agent CLI and try again.")?;
    ensure!(
        authenticated(selected) != Some(false),
        "Sign in with your selected agent's CLI and try again."
    );
    if let Some(a) = &selected.adapter {
        return Ok(a.clone());
    }
    let folder = data_dir()?;
    Registry::load(&folder)?
        .entry(&selected.id)
        .context("Refresh the registry to get the selected adapter.")?
        .install(&folder)
}

fn unpack(file: &mut fs::File, spec: &Binary, dir: &Path) -> Result<()> {
    ensure!(
        local(Path::new(&spec.cmd)),
        "Invalid agent executable path."
    );
    file.rewind()?;
    let mut hasher = Sha256::new();
    io::copy(file, &mut hasher)?;
    ensure!(
        hex::encode(hasher.finalize()).eq_ignore_ascii_case(&spec.sha256),
        "The adapter download failed verification. Refresh the registry and retry."
    );
    file.rewind()?;
    let mut budget = 2u64 * 1024 * 1024 * 1024;
    let mut extract = |path: &Path, input: &mut dyn Read, mode: u32| -> Result<()> {
        ensure!(local(path), "The archive contains an invalid file path.");
        let dest = dir.join(path);
        fs::create_dir_all(dest.parent().unwrap())?;
        let mut out = fs::File::create_new(&dest)?;
        let n = io::copy(&mut input.take(budget + 1), &mut out)?;
        ensure!(
            n <= budget,
            "The unpacked agent exceeds the available space."
        );
        budget -= n;
        if mode & 0o111 != 0 {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                out.set_permissions(fs::Permissions::from_mode(0o755))?;
            }
        }
        Ok(())
    };
    if spec.archive.ends_with(".zip") {
        let mut archive = zip::ZipArchive::new(file)?;
        for i in 0..archive.len() {
            let mut member = archive.by_index(i)?;
            ensure!(
                !member.is_symlink(),
                "Unexpected link in the adapter download."
            );
            if member.is_dir() {
                continue;
            }
            let path = member.enclosed_name().context("Invalid archive path.")?;
            let mode = member.unix_mode().unwrap_or_default();
            extract(&path, &mut member, mode)?;
        }
    } else if spec.archive.ends_with(".tar.gz") || spec.archive.ends_with(".tgz") {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
        for entry in tar.entries()? {
            let mut entry = entry?;
            if entry.header().entry_type().is_dir() {
                continue;
            }
            ensure!(
                entry.header().entry_type().is_file(),
                "Unexpected link in the adapter download."
            );
            let path = entry.path()?.into_owned();
            let mode = entry.header().mode()?;
            extract(&path, &mut entry, mode)?;
        }
    } else if spec.archive.ends_with(".bz2") {
        bail!("This archive requires bzip2. Install the adapter locally and add it to PATH.");
    } else {
        extract(Path::new(&spec.cmd), file, 0o755)?;
    }
    let exe = dir.join(&spec.cmd);
    ensure!(
        exe.is_file(),
        "The registry executable is missing from this package."
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(exe, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}
fn install_npm(pkg: &Package, dir: &Path) -> Result<(PathBuf, Vec<String>)> {
    let (base, version) = pkg
        .package
        .rsplit_once('@')
        .context("The registry package needs an exact version.")?;
    let valid = if let Some(scope) = base.strip_prefix('@') {
        scope
            .split_once('/')
            .is_some_and(|(a, b)| slug(a) && slug(b))
    } else {
        slug(base)
    };
    ensure!(
        valid
            && !base.starts_with('-')
            && slug(version)
            && version.starts_with(|x: char| x.is_ascii_digit()),
        "Invalid adapter package."
    );
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let done = Command::new(npm)
        .current_dir(dir)
        .args([
            "install",
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
            "--no-save",
            "--package-lock=false",
            "--",
        ])
        .arg(&pkg.package)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    ensure!(
        done.success(),
        "The agent package could not be installed. Check Node.js and your connection."
    );
    let modules = dir.join("node_modules");
    let package: serde_json::Value =
        serde_json::from_slice(&fs::read(modules.join(base).join("package.json"))?)?;
    let name = package["bin"]
        .as_object()
        .and_then(|bins| bins.keys().next())
        .map(String::as_str)
        .unwrap_or_else(|| base.rsplit('/').next().unwrap());
    ensure!(slug(name), "Invalid package executable.");
    let launch = PathBuf::from("node_modules/.bin").join(if cfg!(windows) {
        format!("{name}.cmd")
    } else {
        name.into()
    });
    ensure!(
        dir.join(&launch)
            .canonicalize()?
            .starts_with(dir.canonicalize()?),
        "The packaged adapter points outside its folder."
    );
    Ok((launch, pkg.args.clone()))
}
impl Entry {
    pub fn install(&self, folder: &Path) -> Result<Agent> {
        let id = canonical_id(&self.id);
        ensure!(
            slug(id) && slug(&self.version),
            "Invalid agent name or release."
        );
        fs::create_dir_all(folder)?;
        let stage = tempfile::tempdir_in(folder)?;
        let dist = &self.distribution;
        let (relative, args) = if let Some(spec) = dist
            .binary
            .get(&platform())
            .filter(|d| d.sha256.len() == 64)
        {
            let mut archive = tempfile::tempfile_in(folder)?;
            let limit = 768 * 1024 * 1024;
            let n = io::copy(
                &mut fetch(&spec.archive, 300)?.take(limit + 1),
                &mut archive,
            )?;
            ensure!(
                n <= limit,
                "The agent archive is too large. Install it with its CLI."
            );
            unpack(&mut archive, spec, stage.path())?;
            (PathBuf::from(&spec.cmd), spec.args.clone())
        } else if let Some(package) = &dist.npx {
            install_npm(package, stage.path())?
        } else if let Some(pkg) = &dist.uvx {
            let name = pkg.package.replace('@', "==");
            let (executable_name, version) = name
                .split_once("==")
                .context("Expected a versioned Python agent.")?;
            ensure!(
                slug(executable_name) && !executable_name.starts_with('-') && slug(version),
                "Invalid Python adapter."
            );
            let uvx = locate(
                "uvx",
                &env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>(),
            )
            .context("Install uv to add this adapter.")?;
            let mut args = vec![name];
            args.extend(pkg.args.clone());
            let agent = Agent::new(id, &self.name, uvx, args);
            project::save_json(&folder.join(format!("{id}.json")), &agent)?;
            return Ok(agent);
        } else {
            bail!("There is no verified adapter for this computer. Add its executable to PATH.")
        };
        ensure!(
            executable(&stage.path().join(&relative)),
            "The installed adapter is not executable. Check its permissions."
        );
        let destination = folder.join(format!("{id}-{}", self.version));
        if !destination.exists() {
            fs::rename(stage.path(), &destination)?;
        }
        let command = destination.join(relative);
        ensure!(
            executable(&command) && command.canonicalize()?.starts_with(folder.canonicalize()?),
            "Repair the installed adapter folder and try again."
        );
        let agent = Agent::new(id, &self.name, command, args);
        project::save_json(&folder.join(format!("{id}.json")), &agent)?;
        Ok(agent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn registry_is_cached_and_resolution_uses_its_package_names() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let value = serde_json::json!({"version":"1.0.0","agents":[{"id":"codex-acp","name":"Codex","version":"1.2.3","distribution":{"npx":{"package":"@example/alternate-acp@1.2.3","args":["acp"]}}}]});
        project::save_json(&dir.path().join("registry.json"), &value)?;
        let db = Registry::load(dir.path())?;
        assert_eq!(
            db.entry("codex")
                .unwrap()
                .distribution
                .npx
                .as_ref()
                .unwrap()
                .package,
            "@example/alternate-acp@1.2.3"
        );
        assert!(db.entry("absent").is_none());
        Ok(())
    }
    #[test]
    fn discovered_cli_does_not_imply_installed_adapter() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let test_bin = std::env::current_exe()?;
        let exe = |name: &str| {
            dir.path()
                .join(format!("{name}{}", env::consts::EXE_SUFFIX))
        };
        fs::copy(&test_bin, exe("codex"))?;
        fs::copy(&test_bin, exe("gemini"))?;
        let slots = discover_at(&[dir.path().into()], dir.path(), &[]);
        assert_eq!(slots.len(), 2);
        assert!(slots[0].adapter.is_none());
        assert_eq!(slots[1].adapter.as_ref().unwrap().args, ["--acp"]);
        fs::copy(&test_bin, exe("codex-acp"))?;
        let custom = Agent::new("local", "Local", test_bin, vec![]);
        let slots = discover_at(&[dir.path().into()], dir.path(), &[custom]);
        assert!(slots[0].adapter.is_some());
        assert_eq!(slots[2].id, "local");
        Ok(())
    }
    fn bundle(names: &[&str]) -> Result<(fs::File, Binary)> {
        let file = tempfile::tempfile()?;
        let mut zip = zip::ZipWriter::new(file);
        for name in names {
            zip.start_file(
                *name,
                zip::write::SimpleFileOptions::default().unix_permissions(0o755),
            )?;
            zip.write_all(b"local test distribution")?;
        }
        let mut file = zip.finish()?;
        file.rewind()?;
        let mut h = Sha256::new();
        io::copy(&mut file, &mut h)?;
        Ok((
            file,
            Binary {
                cmd: "./agent".into(),
                archive: "https://example.invalid/agent.zip".into(),
                sha256: hex::encode(h.finalize()),
                args: vec![],
            },
        ))
    }
    #[test]
    fn installer_checks_hash_paths_and_companion_modes() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let (mut file, spec) = bundle(&["agent", "bin/companion"])?;
        let mut bad = spec.clone();
        bad.sha256 = "0".repeat(64);
        assert!(unpack(&mut file, &bad, folder.path()).is_err());
        assert!(!folder.path().join("agent").exists());
        unpack(&mut file, &spec, folder.path())?;
        assert!(executable(&folder.path().join("bin/companion")));
        let nested = folder.path().join("unpack");
        fs::create_dir(&nested)?;
        let (mut file, spec) = bundle(&["../escape", "agent"])?;
        assert!(unpack(&mut file, &spec, &nested).is_err());
        assert!(!folder.path().join("escape").exists());
        assert!(!local(Path::new("/outside")));
        Ok(())
    }
}
