//! An update is a two-phase operation. The helper authenticates and stages the
//! package while the old UI can still report errors. It must then receive an
//! explicit commit from the normal exit path and observe the parent exit.
use crate::{
    Error, Installer, Manager, Result, archive, platform,
    update::{installers, running_version},
};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    time::{Duration, Instant},
};

#[cfg(unix)]
mod exchange;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod native;
#[cfg(windows)]
#[path = "windows.rs"]
mod native;
#[cfg(any(windows, test))]
mod signed;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub enum Operation {
    Install {
        version: Version,
        format: String,
        sha256: String,
    },
    Rollback {
        version: Version,
    },
}

impl Operation {
    pub fn install(selected: &Installer) -> Self {
        Self::Install {
            version: selected.version.clone(),
            format: selected.format.to_owned(),
            sha256: selected.artifact.sha256.clone(),
        }
    }
    pub fn version(&self) -> &Version {
        match self {
            Self::Install { version, .. } | Self::Rollback { version } => version,
        }
    }
    pub fn rollback(&self) -> bool {
        matches!(self, Self::Rollback { .. })
    }

    // The request selects an offer. It never supplies an artifact location,
    // installation command, public key or destination.
    fn authorize(&self, manager: &Manager, current: &Version) -> Result<Installer> {
        let signed = manager.catalog()?;
        installers(&signed, &manager.target, current)?
            .into_iter()
            .find(|i| Self::install(i) == *self && i.format == native::FORMAT)
            .ok_or(Error::ChangedInstaller)
    }
}

#[derive(Default)]
pub struct Availability {
    pub format: Option<&'static str>,
    pub rollback: Option<Operation>,
    pub notice: Option<&'static str>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    parent: u32,
    program: PathBuf,
    op: Operation,
}

fn executable(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn program() -> Result<PathBuf> {
    let app = std::env::current_exe()?.canonicalize()?;
    let bin = app.parent().ok_or(Error::Location)?;
    if app != executable(bin, &project::BRAND.name) || project::resources().is_none() {
        return Err(Error::Location);
    }
    Ok(app)
}

/// An AppImage's resource tree is mounted in a transient folder. Only use
/// the launcher's real location after the same checks required for updates.
#[cfg(target_os = "linux")]
pub(crate) fn appimage_directory() -> Option<PathBuf> {
    Some(
        native::installed(&program().ok()?)
            .ok()?
            .parent()?
            .to_owned(),
    )
}

/// The new executable must be able to load without a window, find the packaged
/// tools and render dependencies, and report its own compiled version.
pub fn health() -> Result<()> {
    let app = program()?;
    let bin = app.parent().ok_or(Error::Location)?;
    let resources = project::resources().ok_or(Error::Location)?;
    if !resources.join("launch-brief.json").is_file() || !resources.join("launch-demo").is_dir() {
        return Err(Error::UnsafeUpdate);
    }
    for tool in [
        "cutroom-updater",
        "cutroom-cli",
        "cutroom-mcp",
        "cutroom-brain",
        "cutroom-index",
        "ffmpeg",
        "ffprobe",
    ] {
        crate::verify_executable(&executable(bin, tool), &platform())
            .map_err(|_| Error::UnsafeUpdate)?;
    }
    for editor in [crate::App::Video, crate::App::Motion] {
        let folder = resources.join("modules").join(editor.id());
        let manifest =
            toml::from_str::<crate::Manifest>(&fs::read_to_string(folder.join("module.toml"))?)
                .map_err(|_| Error::UnsafeUpdate)?;
        if manifest != crate::Manifest::pinned(editor, crate::pins().bundle_revision).metadata() {
            return Err(Error::UnsafeUpdate);
        }
        for cli in [false, true] {
            crate::verify_executable(
                &folder.join("bin").join(editor.executable(cli)),
                &platform(),
            )?;
        }
    }
    Ok(())
}

fn probe(program: &Path, version: &Version) -> Result<()> {
    let mut process = project::worker_command(program);
    native::clean_environment(&mut process);
    let mut child = process
        .arg("--update-health")
        .arg(version.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(exit) = child.try_wait()? {
            return if exit.success() {
                Ok(())
            } else {
                Err(Error::UnsafeUpdate)
            };
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::UnsafeUpdate);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn copy_checked(manager: &Manager, offer: &Installer, target: &Path) -> Result<()> {
    let path = manager.installer_path(offer)?;
    if !path.symlink_metadata()?.is_file() {
        return Err(Error::InstallerIntegrity);
    }
    let mut out = File::create_new(target)?;
    archive::copy_verified(File::open(path)?, &offer.artifact, &mut out, |_, _| true).map_err(
        |err| {
            if err == Error::Integrity {
                Error::InstallerIntegrity
            } else {
                err
            }
        },
    )?;
    out.sync_all()?;
    Ok(())
}

fn digest(path: &Path) -> Result<String> {
    // Include names and boundaries. Never follow a link inside a backup.
    fn visit(path: &Path, hash: &mut Sha256) -> Result<()> {
        let meta = path.symlink_metadata()?;
        if meta.is_dir() {
            let mut entries = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
            entries.sort_by_key(|e| e.file_name());
            hash.update(b"D");
            hash.update((entries.len() as u64).to_le_bytes());
            for item in entries {
                let name = item.file_name();
                let bytes = name.as_encoded_bytes();
                hash.update((bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
                visit(&item.path(), hash)?;
            }
        } else if meta.is_file() {
            hash.update(b"F");
            hash.update(meta.len().to_le_bytes());
            io::copy(&mut File::open(path)?, hash)?;
        } else {
            return Err(Error::UnsafeUpdate);
        }
        Ok(())
    }
    let mut hash = Sha256::new();
    visit(path, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

fn updates(manager: &Manager) -> PathBuf {
    manager.home.root.join("updates")
}

fn receipt_path(manager: &Manager, app: &Path) -> PathBuf {
    let id = hex::encode(Sha256::digest(app.as_os_str().as_encoded_bytes()));
    updates(manager).join(format!("rollback-{id}.json"))
}

/// Read only the small receipt here. Authentication of its contents happens
/// again in the helper, after the user's explicit decision to restart.
pub fn availability(manager: &Manager) -> Availability {
    let Ok(app) = program().and_then(|path| native::installed(&path)) else {
        return Availability::default();
    };
    let notice = match fs::read(updates(manager).join("last-result")).as_deref() {
        Ok(b"updated") => Some("Update installed. The previous version is available in Updates."),
        Ok(b"restored") => {
            Some("The previous app version was restored. Your projects are unchanged.")
        }
        Ok(b"failed") => {
            Some("The update could not finish. Check your installation and try again.")
        }
        _ => None,
    };
    Availability {
        format: Some(native::FORMAT),
        rollback: native::previous(manager, &app, &running_version())
            .ok()
            .map(|version| Operation::Rollback { version }),
        notice,
    }
}

pub struct Permit(ChildStdin);
impl Permit {
    /// Drop without committing on any shutdown error, crash or veto.
    pub fn commit(mut self) -> Result<()> {
        self.0.write_all(b"commit\n")?;
        self.0.flush()?;
        Ok(())
    }
}

pub fn prepare(op: Operation) -> Result<Permit> {
    let program = program()?;
    native::installed(&program)?;
    let updater = executable(program.parent().ok_or(Error::Location)?, "cutroom-updater");
    let (mut command, _copy) = native::helper(&updater)?;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut tx = child.stdin.take().ok_or(Error::Storage)?;
    let mut reply = String::new();
    let request = Request {
        parent: std::process::id(),
        program,
        op,
    };
    serde_json::to_writer(&mut tx, &request).map_err(|_| Error::Storage)?;
    tx.write_all(b"\n")?;
    tx.flush()?;
    BufReader::new(child.stdout.take().ok_or(Error::Storage)?)
        .take(128)
        .read_line(&mut reply)?;
    if reply == "ready\n" {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Ok(Permit(tx));
    }
    drop(tx);
    let _ = child.wait();
    Err(match reply.trim() {
        "location" => Error::Location,
        "busy" => Error::UpdateInUse,
        "changed" => Error::ChangedInstaller,
        "network" => Error::Network,
        _ => Error::UnsafeUpdate,
    })
}

fn handoff(input: &mut impl BufRead, output: &mut impl Write, request: Request) -> Result<()> {
    let manager = Manager::standard();
    let folder = updates(&manager);
    fs::create_dir_all(&folder)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join("updater.lock"))?;
    lock.try_lock().map_err(|_| Error::UpdateInUse)?;
    let parent = native::parent(&request)?;
    let app = native::installed(&request.program)?;
    let staged = native::stage(&manager, &app, &request.op, &running_version())?;
    output.write_all(b"ready\n")?;
    output.flush()?;
    let mut message = String::new();
    input.take(16).read_line(&mut message)?;
    if message != "commit\n" {
        return Err(Error::Cancelled);
    }
    native::wait(parent)?;
    let result = staged.activate(&manager, &app);
    let status = if result.is_err() {
        "failed"
    } else if request.op.rollback() {
        "restored"
    } else {
        "updated"
    };
    let _ = project::atomic_write(&folder.join("last-result"), status.as_bytes());
    drop(lock);
    let mut command = project::worker_command(native::launch(&app));
    native::clean_environment(&mut command);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    result
}

pub fn serve() -> Result<()> {
    let mut input = io::stdin().lock();
    let mut header = String::new();
    input.by_ref().take(16 * 1024).read_line(&mut header)?;
    let req = serde_json::from_str(&header).map_err(|_| Error::UnsafeUpdate)?;
    let mut stdout = io::stdout().lock();
    let result = handoff(&mut input, &mut stdout, req);
    if let Err(e) = &result {
        let _ = writeln!(
            stdout,
            "{}",
            match e {
                Error::Location => "location",
                Error::ChangedInstaller => "changed",
                Error::UpdateInUse => "busy",
                Error::Network => "network",
                _ => "unsafe",
            }
        );
    }
    result
}

#[cfg(test)]
mod tests;
