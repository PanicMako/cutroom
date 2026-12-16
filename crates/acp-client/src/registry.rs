use crate::{KNOWN_AGENTS, launch_args, search};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read, Seek},
    path::{Component, Path, PathBuf},
    process::Stdio,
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
    let path = env::var_os("CUTROOM_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs.data_local_dir().into())
        .join("agents");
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
    let address = url::Url::parse(url)?;
    let local = address.scheme() == "http"
        && matches!(address.host(),Some(url::Host::Ipv4(ip)) if ip.is_loopback());
    ensure!(
        (address.scheme() == "https" || local)
            && address.username().is_empty()
            && address.password().is_none(),
        "Use HTTPS or a local registry mirror."
    );
    let mut config = ureq::Agent::config_builder()
        .https_only(!local)
        .timeout_global(Some(Duration::from_secs(timeout)));
    if local {
        config = config.max_redirects(0).proxy(None);
    }
    let agent: ureq::Agent = config.build().into();
    let response = agent.get(url).call()?;
    ensure!(
        response.status().is_success(),
        "The registry could not send this agent. Retry the download."
    );
    Ok(response.into_body().into_reader())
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
        let key = match canonical_id(id) {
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
pub fn canonical_id(id: &str) -> &str {
    match id {
        "codex-acp" => "codex",
        "claude-acp" | "claude-agent-acp" | "claude-code-acp" => "claude",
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
    (agent.id == id && agent.command.is_absolute() && executable(&agent.command)).then_some(agent)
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
            let executable = locate(adapter, dirs).or_else(|| {
                if id != "claude" {
                    return None;
                }
                ["claude-code-acp", "claude-acp"]
                    .into_iter()
                    .find_map(|name| locate(name, dirs))
            });
            executable.map(|path| {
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
        a.id = canonical_id(&a.id).into();
        if !a.command.is_absolute()
            && let Some(path) = a.command.to_str().and_then(|p| locate(p, dirs))
        {
            a.command = path;
        }
        if a.command.is_absolute() && executable(&a.command) {
            let cli = found
                .iter()
                .find(|d| d.id == a.id)
                .and_then(|d| d.cli.clone());
            found.retain(|d| d.id != a.id);
            found.push(Detected {
                id: a.id.clone(),
                cli,
                adapter: Some(a),
            });
        }
    }
    found.retain(|a| {
        slug(&a.id)
            && !matches!(a.id.as_str(), "mock" | "mock-agent" | "rules" | "auto")
            && !disabled(folder, &a.id)
            && !a
                .adapter
                .as_ref()
                .is_some_and(|a| a.command.file_stem().is_some_and(|n| n == "mock-agent"))
    });
    found
}
pub fn discover() -> Result<Vec<Detected>> {
    let folder = data_dir()?;
    let extra: Vec<Agent> = fs::read(folder.join("custom.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    Ok(discover_at(&search::dirs(), &folder, &extra))
}
/// Canonical provider ids are also used by the updater, profile and command
/// line. Only the provider CLI handles login. Never accept credentials here.
pub fn login_command(id: &str) -> Option<&'static str> {
    match canonical_id(id) {
        "codex" => Some("codex login"),
        "claude" => Some("claude auth login"),
        _ => None,
    }
}

/// Only trust packages the manager both registered and recorded as its own.
/// An arbitrary command from PATH or custom.json never grants that trust.
fn managed_root(adapter: &Agent, folder: &Path) -> Option<PathBuf> {
    let id = adapter.id.as_str();
    if installed(folder, id).as_ref() != Some(adapter) {
        return None;
    }
    let relative = adapter.command.strip_prefix(folder).ok()?;
    let Component::Normal(package) = relative.components().next()? else {
        return None;
    };
    let name = package.to_str()?;
    let managed: Vec<String> = serde_json::from_slice(&fs::read(receipt(folder, id)).ok()?).ok()?;
    if !slug(name) || !name.starts_with(&format!("{id}-")) || !managed.iter().any(|s| s == name) {
        return None;
    }
    let root = folder.join(package);
    let base = root.canonicalize().ok()?;
    if root.is_symlink()
        || base.parent()? != folder.canonicalize().ok()?
        || !adapter.command.canonicalize().ok()?.starts_with(&base)
    {
        return None;
    }
    Some(root)
}

/// Some registry builds include the provider CLI beside its ACP adapter.
fn companion(detected: &Detected, folder: &Path) -> Option<PathBuf> {
    let id = detected.id.as_str();
    login_command(id)?;
    let adapter = detected.adapter.as_ref()?;
    if adapter.id != id {
        return None;
    }
    let root = managed_root(adapter, folder)?;
    let sibling = locate(id, &[adapter.command.parent()?.to_owned()])?;
    if !sibling
        .canonicalize()
        .ok()?
        .starts_with(root.canonicalize().ok()?)
    {
        return None;
    }
    Some(sibling)
}

fn companion_login(id: &str, cli: &Path) -> Option<String> {
    let (_, args) = login_command(id)?.split_once(' ')?;
    let path = cli.to_str()?;
    if !cli.is_absolute() || path.chars().any(char::is_control) {
        return None;
    }
    // Commands are only displayed or copied. Quote the entire executable,
    // even for spaces, quotes and shell metacharacters in the home folder.
    #[cfg(windows)]
    return Some(format!("& '{}' {args}", path.replace('\'', "''")));
    #[cfg(not(windows))]
    Some(format!("'{}' {args}", path.replace('\'', "'\\''")))
}

pub(crate) fn check_login(agent: &Detected) -> (Option<bool>, Option<String>) {
    if let Some(cli) = &agent.cli {
        return (login_status(&agent.id, cli), None);
    }
    let Some(cli) = data_dir().ok().and_then(|dir| companion(agent, &dir)) else {
        return (None, None);
    };
    let result = login_status(&agent.id, &cli);
    (result, companion_login(&agent.id, &cli))
}

pub fn authenticated(agent: &Detected) -> Option<bool> {
    check_login(agent).0
}

fn login_status(id: &str, cli: &Path) -> Option<bool> {
    let mut cmd = search::command(cli);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match id {
        "codex" => cmd.args(["login", "status"]),
        "claude" => cmd.args(["auth", "status"]),
        _ => return None,
    };
    // Broken runtime shims should never leave a settings check hanging.
    let mut child = cmd.spawn().ok()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        match child.try_wait() {
            Ok(Some(result)) => return result.code().map(|code| code == 0),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(35))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}
pub fn resolve(id: &str) -> Result<Agent> {
    let id = canonical_id(id);
    let detected = discover()?;
    let selected = if id == "auto" {
        let mut available = None;
        for agent in &detected {
            match authenticated(agent) {
                Some(true) => {
                    available = Some((agent, Some(true)));
                    break;
                }
                None if agent.adapter.is_some() && available.is_none() => {
                    available = Some((agent, None))
                }
                _ => {}
            }
        }
        available
    } else {
        detected
            .iter()
            .find(|a| a.id == id)
            .map(|a| (a, authenticated(a)))
    };
    let (selected, signed_in) = selected
        .ok_or(crate::AgentProblem("No usable ACP agent was found. Install an adapter and sign in, or choose offline auto-edit with --agent rules."))?;
    if signed_in == Some(false) {
        if selected.cli.is_none() {
            return Err(crate::AgentProblem("The bundled provider CLI is signed out. Open Choose an agent and check the connection to copy its sign-in command.").into());
        }
        return Err(crate::AgentProblem(match selected.id.as_str() {
            "codex" => "Codex is signed out. Run codex login in a terminal, then try again.",
            "claude" => {
                "Claude Code is signed out. Run claude auth login in a terminal, then try again."
            }
            _ => "Sign in with the selected agent’s CLI and try again.",
        })
        .into());
    }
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
fn npm_runtime(dirs: &[PathBuf]) -> Result<PathBuf> {
    let (Some(npm), Some(_)) = (locate("npm", dirs), locate("node", dirs)) else {
        return Err(crate::AgentProblem(
            "This adapter needs Node.js and npm. Install Node.js LTS with npm, then retry.",
        )
        .into());
    };
    Ok(npm)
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
    let npm = npm_runtime(&search::dirs())?;
    // npm otherwise walks up to an unrelated workspace (including the user's
    // home directory) and can install there or enforce its devEngines.
    fs::write(
        dir.join("package.json"),
        br#"{"name":"cutroom-adapter","private":true,"version":"0.0.0"}"#,
    )?;
    let done = search::command(npm)
        .current_dir(dir)
        .args(["install", "--prefix"])
        .arg(dir)
        .args([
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
        .status()
        .context(crate::AgentProblem(
            "Cutroom could not start npm. Check your Node.js installation and retry.",
        ))?;
    ensure!(
        done.success(),
        crate::AgentProblem(
            "npm could not install the adapter. Check Node.js, disk space and your connection, then retry."
        )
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
    fn native_binary(&self) -> Option<&Binary> {
        self.distribution
            .binary
            .get(&platform())
            .filter(|d| d.sha256.len() == 64 && d.sha256.bytes().all(|b| b.is_ascii_hexdigit()))
    }

    pub fn can_install(&self) -> bool {
        self.native_binary().is_some()
            || self.distribution.npx.is_some()
            || self.distribution.uvx.is_some()
    }

    pub fn runtime_hint(&self) -> &'static str {
        if self.native_binary().is_some() {
            "Native"
        } else if self.distribution.npx.is_some() {
            "Node.js + npm"
        } else if self.distribution.uvx.is_some() {
            "uv"
        } else {
            "Manual setup"
        }
    }

    pub fn install(&self, folder: &Path) -> Result<Agent> {
        let id = canonical_id(&self.id);
        ensure!(
            slug(id) && slug(&self.version),
            "Invalid agent name or release."
        );
        let _lease = agent_lock(folder, id, false)?;
        // Keep the verified tree at a unique path. A version-named directory
        // may predate this install or belong to someone else. Never reuse it.
        let stage = tempfile::Builder::new()
            .prefix(&format!("{id}-{}-", self.version))
            .tempdir_in(folder)?;
        let dist = &self.distribution;
        let (relative, args) = if let Some(spec) = self.native_binary() {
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
            let uvx = locate("uvx", &search::dirs()).context(crate::AgentProblem(
                "This adapter needs uv. Install uv with uvx, then retry.",
            ))?;
            let mut args = vec![name];
            args.extend(pkg.args.clone());
            let agent = Agent::new(id, &self.name, uvx, args);
            register(folder, &agent, None)?;
            return Ok(agent);
        } else {
            return Err(crate::AgentProblem("No verified package for this computer. Install the adapter separately and register it in agents/custom.json.").into());
        };
        let command = stage.path().join(relative);
        ensure!(
            executable(&command)
                && command
                    .canonicalize()?
                    .starts_with(stage.path().canonicalize()?),
            "Repair the installed adapter folder and try again."
        );
        let previous = installed(folder, id).and_then(|agent| managed_root(&agent, folder));
        let package = stage
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| slug(s))
            .context("Choose a valid installation folder.")?;
        let agent = Agent::new(id, &self.name, command, args);
        // Only the atomic registration makes this directory discoverable.
        // Retain the new files even if a disabled marker cannot be cleared.
        let result = register(folder, &agent, Some(package.to_owned()));
        if result.is_ok() || installed(folder, id).as_ref() == Some(&agent) {
            let _ = stage.keep();
        }
        result?;
        if let Some(root) = previous {
            // An in-use executable can delay removal on Windows. The receipt
            // retains its name so a later uninstall can retry the cleanup.
            let _ = fs::remove_dir_all(root);
        }
        Ok(agent)
    }
}

#[derive(Clone, Debug)]
pub struct InstalledAgent {
    pub agent: Agent,
    pub enabled: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentAction {
    Disable,
    Enable,
    Uninstall,
}
fn disabled(folder: &Path, id: &str) -> bool {
    folder.join("disabled").join(id).is_file()
}
fn agent_lock(folder: &Path, id: &str, shared: bool) -> Result<fs::File> {
    ensure!(
        slug(id) && !matches!(id, "custom" | "registry"),
        "Choose a registered agent."
    );
    let base = folder.join("locks");
    fs::create_dir_all(&base)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(base.join(id))?;
    if shared {
        lock.try_lock_shared()
    } else {
        lock.try_lock()
    }
    .context("This agent is in use. Finish its task first.")?;
    Ok(lock)
}
pub(crate) fn session_lease(id: &str) -> Result<fs::File> {
    let folder = data_dir()?;
    let lease = agent_lock(&folder, id, true)?;
    ensure!(
        !disabled(&folder, id),
        "Enable this agent in Modules before starting a task."
    );
    Ok(lease)
}
fn receipt(folder: &Path, id: &str) -> PathBuf {
    folder.join("receipts").join(format!("{id}.json"))
}
fn owned(folder: &Path, id: &str) -> Result<Vec<String>> {
    let path = receipt(folder, id);
    if path.is_file() {
        return Ok(serde_json::from_slice(&fs::read(path)?)?);
    }
    // Register a pre-store install only if its executable lives directly
    // inside a matching version folder. PATH and uvx are never removed.
    let mut dirs = vec![];
    if let Some(agent) = installed(folder, id)
        && let Ok(rel) = agent.command.strip_prefix(folder)
        && let Some(Component::Normal(name)) = rel.components().next()
        && let Some(name) = name.to_str()
        && name.starts_with(&format!("{id}-"))
        && slug(name)
    {
        dirs.push(name.to_owned());
    }
    Ok(dirs)
}
fn register(folder: &Path, agent: &Agent, installation: Option<String>) -> Result<()> {
    let id = &agent.id;
    let mut dirs = owned(folder, id)?;
    if let Some(dir) = installation
        && !dirs.contains(&dir)
    {
        dirs.push(dir);
    }
    fs::create_dir_all(folder.join("receipts"))?;
    project::save_json(&receipt(folder, id), &dirs)?;
    project::save_json(&folder.join(format!("{id}.json")), agent)?;
    if disabled(folder, id) {
        fs::remove_file(folder.join("disabled").join(id))?;
    }
    Ok(())
}
pub fn managed_agents(folder: &Path) -> Result<Vec<InstalledAgent>> {
    let mut list = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json")
            && let Some(id) = path.file_stem().and_then(|s| s.to_str())
            && !matches!(id, "registry" | "custom")
            && let Some(agent) = installed(folder, id)
        {
            list.push(InstalledAgent {
                agent,
                enabled: !disabled(folder, id),
            });
        }
    }
    list.sort_by(|a, b| a.agent.name.cmp(&b.agent.name));
    Ok(list)
}
pub fn manage_agent(folder: &Path, id: &str, action: AgentAction) -> Result<()> {
    let _lease = agent_lock(folder, id, false)?;
    ensure!(
        installed(folder, id).is_some(),
        "Install this agent through the registry first."
    );
    let marker = folder.join("disabled").join(id);
    match action {
        AgentAction::Disable => {
            fs::create_dir_all(folder.join("disabled"))?;
            project::atomic_write(&marker, b"disabled")?;
        }
        AgentAction::Enable => {
            if marker.exists() {
                fs::remove_file(marker)?;
            }
        }
        AgentAction::Uninstall => {
            for name in owned(folder, id)? {
                ensure!(
                    slug(&name) && name.starts_with(&format!("{id}-")),
                    "Repair this agent's installation folder."
                );
                let path = folder.join(name);
                if path.exists() {
                    ensure!(
                        !path.is_symlink()
                            && path.canonicalize()?.starts_with(folder.canonicalize()?),
                        "Repair this agent's installation folder."
                    );
                    fs::remove_dir_all(path)?;
                }
            }
            fs::remove_file(folder.join(format!("{id}.json")))?;
            let file = receipt(folder, id);
            if file.exists() {
                fs::remove_file(file)?;
            }
            if marker.exists() {
                fs::remove_file(marker)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn npm_packages_explain_both_missing_tools_before_installing() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dirs = [temp.path().to_owned()];
        let npm = temp.path().join(format!("npm{}", env::consts::EXE_SUFFIX));
        let node = temp.path().join(format!("node{}", env::consts::EXE_SUFFIX));
        let check = || {
            let error = npm_runtime(&dirs).unwrap_err();
            assert!(error.is::<crate::AgentProblem>());
            assert!(error.to_string().contains("Node.js and npm"));
        };
        check();
        fs::copy(env::current_exe()?, &npm)?;
        check();
        fs::copy(env::current_exe()?, &node)?;
        assert_eq!(npm_runtime(&dirs)?, npm);
        fs::remove_file(npm)?;
        check();
        Ok(())
    }

    #[test]
    fn registry_hints_follow_the_installer_precedence() -> Result<()> {
        let mut entry: Entry = serde_json::from_value(serde_json::json!({
            "id":"test", "name":"Test", "version":"1.0.0", "distribution":{}
        }))?;
        assert_eq!(entry.runtime_hint(), "Manual setup");
        assert!(!entry.can_install());
        let package = Package {
            package: "test@1.0.0".into(),
            args: vec![],
        };
        entry.distribution.uvx = Some(package.clone());
        assert_eq!(entry.runtime_hint(), "uv");
        assert!(entry.can_install());
        entry.distribution.npx = Some(package);
        assert_eq!(entry.runtime_hint(), "Node.js + npm");
        let (_, mut spec) = bundle(&["agent"])?;
        entry.distribution.binary.insert(platform(), spec.clone());
        assert_eq!(entry.runtime_hint(), "Native");
        spec.sha256 = "z".repeat(64);
        entry.distribution.binary.insert(platform(), spec.clone());
        assert_eq!(entry.runtime_hint(), "Node.js + npm");
        spec.sha256.clear();
        entry.distribution.binary.insert(platform(), spec);
        assert_eq!(entry.runtime_hint(), "Node.js + npm");
        Ok(())
    }

    #[test]
    fn provider_login_only_uses_a_companion_inside_its_registered_package() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path().join("A user's agents $HOME");
        for id in ["claude", "codex"] {
            let package = format!("{id}-1.0.0");
            let bin = if id == "codex" {
                folder.join(&package).join("node_modules/.bin")
            } else {
                folder.join(&package)
            };
            fs::create_dir_all(&bin)?;
            let cli = bin.join(format!("{id}{}", env::consts::EXE_SUFFIX));
            let exe = bin.join(format!("{id}-acp{}", env::consts::EXE_SUFFIX));
            fs::copy(env::current_exe()?, &exe)?;
            fs::copy(env::current_exe()?, &cli)?;
            let adapter = Agent::new(id, id, exe, vec![]);
            let mut entry = Detected {
                id: id.into(),
                cli: None,
                adapter: Some(adapter.clone()),
            };
            assert!(companion(&entry, &folder).is_none());
            register(&folder, &adapter, None)?;
            assert!(companion(&entry, &folder).is_none());
            register(&folder, &adapter, Some(package))?;
            assert_eq!(companion(&entry, &folder), Some(cli.clone()));
            let command = companion_login(id, &cli).unwrap();
            assert!(command.ends_with(if id == "codex" {
                " login"
            } else {
                " auth login"
            }));
            #[cfg(unix)]
            assert!(command.contains("user'\\''s agents $HOME"));
            #[cfg(windows)]
            assert!(command.starts_with("& '") && command.contains("user''s agents $HOME"));
            assert!(companion_login(id, Path::new("relative")).is_none());
            assert!(companion_login(id, &bin.join("x\nexec")).is_none());
            entry
                .adapter
                .as_mut()
                .unwrap()
                .args
                .push("custom".to_owned());
            assert!(companion(&entry, &folder).is_none());
            #[cfg(unix)]
            {
                entry.adapter = Some(adapter);
                fs::remove_file(&cli)?;
                std::os::unix::fs::symlink(env::current_exe()?, &cli)?;
                assert!(companion(&entry, &folder).is_none());
            }
        }
        Ok(())
    }

    #[test]
    fn discovery_excludes_test_peers_missing_adapters_reserved_ids_and_disabled_tools() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let mock = home.join(format!("mock-agent{}", env::consts::EXE_SUFFIX));
        let executable = std::env::current_exe()?;
        fs::copy(&executable, &mock)?;
        fs::create_dir(home.join("disabled"))?;
        fs::write(home.join("disabled/off"), [])?;
        let agent = |id, command| Agent::new(id, "External agent", command, vec![]);
        let configured = [
            agent("real", executable.clone()),
            agent("mock", executable.clone()),
            agent("mock-agent", executable.clone()),
            agent("rules", executable.clone()),
            agent("auto", executable.clone()),
            agent("off", executable),
            agent("absent", home.join("absent")),
            agent("alternate", mock),
        ];
        let found = discover_at(&[], home, &configured);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "real");
        assert_eq!(found[0].adapter.as_ref(), Some(&configured[0]));
        Ok(())
    }

    #[test]
    fn registered_external_tools_are_leased_but_never_deleted() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().join("agents");
        let command = tmp.path().join(format!("uvx{}", env::consts::EXE_SUFFIX));
        fs::copy(std::env::current_exe()?, &command)?;
        let agent = Agent::new("example", "Example", command.clone(), vec![]);
        register(&home, &agent, None)?;
        let lease = agent_lock(&home, &agent.id, true)?;
        for op in [AgentAction::Disable, AgentAction::Uninstall] {
            assert!(manage_agent(&home, &agent.id, op).is_err());
        }
        drop(lease);
        assert!(manage_agent(&home, "../uvx", AgentAction::Uninstall).is_err());
        manage_agent(&home, &agent.id, AgentAction::Disable)?;
        assert!(!managed_agents(&home)?[0].enabled);
        manage_agent(&home, &agent.id, AgentAction::Uninstall)?;
        assert!(managed_agents(&home)?.is_empty());
        assert!(command.is_file());
        Ok(())
    }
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
    #[test]
    fn registry_and_path_spellings_select_the_same_two_acp_providers() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let install = |name: &str| -> Result<PathBuf> {
            let file = temp
                .path()
                .join(format!("{name}{}", env::consts::EXE_SUFFIX));
            fs::copy(env::current_exe()?, &file)?;
            Ok(file)
        };
        let codex = install("codex")?;
        let claude = install("claude")?;
        let scan = || discover_at(&[temp.path().into()], temp.path(), &[]);
        let cli_only = scan();
        assert_eq!(cli_only.len(), 2);
        assert!(cli_only.iter().all(|entry| entry.adapter.is_none()));
        let codex_adapter = install("codex-acp")?;
        for name in ["claude-agent-acp", "claude-code-acp", "claude-acp"] {
            let path = install(name)?;
            let detected = scan();
            assert_eq!(detected.len(), 2);
            for (item, id, cli, executable) in [
                (&detected[0], "codex", &codex, &codex_adapter),
                (&detected[1], "claude", &claude, &path),
            ] {
                assert_eq!(item.cli.as_ref(), Some(cli));
                let agent = item.adapter.as_ref().unwrap();
                assert_eq!(agent.id, id);
                assert_eq!(&agent.command, executable);
                assert!(agent.args.is_empty());
            }
            assert_eq!(canonical_id(name), "claude");
            assert_eq!(login_command(name), Some("claude auth login"));
            fs::remove_file(path)?;
        }
        assert_eq!(canonical_id("codex-acp"), "codex");
        assert_eq!(login_command("codex-acp"), Some("codex login"));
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

    // Exercise the real download, digest, extraction and registration code.
    // A single-use loopback source keeps this independent of registry changes.
    fn install_release(folder: &Path, valid: bool) -> Result<Agent> {
        use std::{io::BufRead, net::TcpListener};
        let (mut file, mut binary) = bundle(&["agent", "companion"])?;
        file.rewind()?;
        let source = TcpListener::bind("127.0.0.1:0")?;
        binary.archive = format!("http://{}/agent.zip", source.local_addr()?);
        if !valid {
            binary.sha256 = "0".repeat(64);
        }
        let release = Entry {
            id: "codex-acp".into(),
            name: "Codex".into(),
            version: "1.0.0".into(),
            description: String::new(),
            distribution: Distribution {
                binary: BTreeMap::from([(platform(), binary)]),
                ..Default::default()
            },
        };
        let send = std::thread::spawn(move || -> Result<()> {
            let (mut stream, _) = source.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            for line in io::BufReader::new(&stream).lines() {
                if line?.is_empty() {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                file.metadata()?.len()
            )?;
            io::copy(&mut file, &mut stream)?;
            Ok(())
        });
        let installed = release.install(folder);
        send.join().unwrap()?;
        installed
    }

    #[test]
    fn reinstall_activates_the_verified_bytes_and_protects_the_existing_copy_on_failure()
    -> Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path();
        let first = install_release(folder, true)?;
        let companion = first.command.parent().unwrap().join("companion");
        fs::write(&companion, b"damaged")?;
        assert!(install_release(folder, false).is_err());
        assert_eq!(installed(folder, "codex"), Some(first.clone()));
        assert_eq!(fs::read(&companion)?, b"damaged");
        let repaired = install_release(folder, true)?;
        let current = repaired.command.parent().unwrap().join("companion");
        assert_eq!(fs::read(&current)?, b"local test distribution");
        assert_eq!(installed(folder, "codex"), Some(repaired.clone()));
        assert!(!companion.exists() || current == companion);
        manage_agent(folder, "codex", AgentAction::Uninstall)?;
        assert!(!first.command.exists() && !repaired.command.exists());
        Ok(())
    }

    #[test]
    fn install_does_not_adopt_a_preexisting_unregistered_folder() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path();
        let unrelated = folder.join("codex-1.0.0");
        fs::create_dir(&unrelated)?;
        let preexisting = unrelated.join("agent");
        fs::copy(env::current_exe()?, &preexisting)?;
        let fresh = install_release(folder, true)?;
        assert!(!fresh.command.starts_with(&unrelated));
        assert_eq!(fs::read(&fresh.command)?, b"local test distribution");
        manage_agent(folder, "codex", AgentAction::Uninstall)?;
        assert!(preexisting.is_file());
        Ok(())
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
