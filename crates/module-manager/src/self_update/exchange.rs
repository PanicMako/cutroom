//! Both POSIX targets can exchange two names atomically on the same volume.
//! The old copy remains in the private staging directory until rollback or
//! until the *next* successful update. Never delete an unrecognized backup.
use super::*;
use std::{ffi::CString, os::unix::ffi::OsStrExt};

pub(super) fn parent(request: &Request) -> Result<u32> {
    // SAFETY: getppid takes no pointers. The kernel supplies the parent ID.
    if unsafe { libc::getppid() } as u32 != request.parent
        || native::parent_path(request.parent)?.canonicalize()? != request.program
    {
        return Err(Error::UnsafeUpdate);
    }
    Ok(request.parent)
}

pub(super) fn wait(parent: u32) -> Result<()> {
    let start = Instant::now();
    // SAFETY: a child is reparented when its parent exits, including a
    // parent whose PID is immediately reused by an unrelated process.
    while unsafe { libc::getppid() } as u32 == parent {
        if start.elapsed() > Duration::from_secs(90) {
            return Err(Error::UpdateInUse);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn swap(first: &Path, second: &Path) -> Result<()> {
    let path = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| Error::Location);
    let a = path(first)?;
    let b = path(second)?;
    // SAFETY: both C strings are live for the whole syscall and both paths
    // have been checked before we get here. Never emulate with two renames.
    let code = unsafe {
        #[cfg(target_os = "macos")]
        {
            libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP)
        }
        #[cfg(target_os = "linux")]
        {
            libc::renameat2(
                libc::AT_FDCWD,
                a.as_ptr(),
                libc::AT_FDCWD,
                b.as_ptr(),
                libc::RENAME_EXCHANGE,
            )
        }
    };
    if code != 0 {
        return Err(Error::Location);
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    installed: Version,
    previous: Version,
    folder: String,
    digest: String,
}

fn location(app: &Path, name: &str) -> Result<PathBuf> {
    let slug = name
        .strip_prefix(".cutroom-backup-")
        .ok_or(Error::UnsafeUpdate)?;
    if slug.len() != 16 || !slug.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(Error::UnsafeUpdate);
    }
    let folder = app.parent().ok_or(Error::Location)?.join(name);
    if !folder.symlink_metadata()?.is_dir() || folder.canonicalize()? != folder {
        return Err(Error::UnsafeUpdate);
    }
    Ok(folder.join(app.file_name().ok_or(Error::Location)?))
}

fn receipt(manager: &Manager, app: &Path, current: &Version) -> Result<Receipt> {
    let info: Receipt = serde_json::from_reader(File::open(receipt_path(manager, app))?)
        .map_err(|_| Error::NoRollback)?;
    if info.installed != *current
        || !info.previous.cmp_precedence(current).is_lt()
        || !location(app, &info.folder)?.exists()
    {
        return Err(Error::NoRollback);
    }
    Ok(info)
}

pub(super) fn previous(manager: &Manager, app: &Path, current: &Version) -> Result<Version> {
    Ok(receipt(manager, app, current)?.previous)
}

fn remove_copy(app: &Path, receipt: &Receipt) -> Result<()> {
    let path = location(app, &receipt.folder)?;
    if digest(&path)? != receipt.digest {
        return Err(Error::UnsafeUpdate);
    }
    if path.is_dir() {
        fs::remove_dir_all(&path)?;
    } else {
        fs::remove_file(&path)?;
    }
    fs::remove_dir(path.parent().ok_or(Error::Location)?)?;
    Ok(())
}

pub(super) struct Staged {
    workspace: Option<tempfile::TempDir>,
    candidate: PathBuf,
    current: Version,
    version: Version,
    old_hash: String,
    new_hash: String,
}

pub(super) fn stage(
    manager: &Manager,
    app: &Path,
    op: &Operation,
    current: &Version,
) -> Result<Staged> {
    match op {
        Operation::Install { .. } => {
            let offer = op.authorize(manager, current)?;
            replacement(app, current, &offer.version, |candidate| {
                native::extract(manager, &offer, app, candidate)
            })
        }
        Operation::Rollback { version } => {
            let info = receipt(manager, app, current)?;
            let candidate = location(app, &info.folder)?;
            if info.previous != *version || digest(&candidate)? != info.digest {
                return Err(Error::UnsafeUpdate);
            }
            native::validate(app, &candidate, version)?;
            Ok(Staged {
                workspace: None,
                candidate,
                current: current.clone(),
                version: version.clone(),
                old_hash: digest(app)?,
                new_hash: info.digest,
            })
        }
    }
}

fn replacement(
    app: &Path,
    current: &Version,
    version: &Version,
    create: impl FnOnce(&Path) -> Result<()>,
) -> Result<Staged> {
    if !version.cmp_precedence(current).is_gt() || app.canonicalize()? != app {
        return Err(Error::UnsafeUpdate);
    }
    let work = tempfile::Builder::new()
        .prefix(".cutroom-backup-")
        .rand_bytes(16)
        .tempdir_in(app.parent().ok_or(Error::Location)?)
        .map_err(|_| Error::Location)?;
    let folder = work
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(Error::Location)?;
    let candidate = location(app, folder)?;
    create(&candidate)?;
    native::validate(app, &candidate, version)?;
    let new_hash = digest(&candidate)?;
    Ok(Staged {
        workspace: Some(work),
        candidate,
        current: current.clone(),
        version: version.clone(),
        old_hash: digest(app)?,
        new_hash,
    })
}

impl Staged {
    pub(super) fn activate(self, manager: &Manager, app: &Path) -> Result<()> {
        self.activate_with(manager, app, |active, version| {
            probe(&native::launch(active), version)
        })
    }

    fn activate_with(
        mut self,
        manager: &Manager,
        app: &Path,
        check: impl FnOnce(&Path, &Version) -> Result<()>,
    ) -> Result<()> {
        let rollback = self.workspace.is_none();
        let old = receipt(manager, app, &self.current).ok();
        let folder = self
            .candidate
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .ok_or(Error::Location)?
            .to_owned();
        if location(app, &folder)? != self.candidate
            || digest(app)? != self.old_hash
            || digest(&self.candidate)? != self.new_hash
        {
            return Err(Error::UnsafeUpdate);
        }
        let path = receipt_path(manager, app);
        if rollback
            && old
                .as_ref()
                .is_none_or(|r| r.folder != folder || r.digest != self.new_hash)
        {
            return Err(Error::NoRollback);
        }
        // Once exchanged, the old working app must survive even a crash or a
        // failed reverse exchange. Never let TempDir drop it.
        swap(app, &self.candidate)?;
        if let Some(dir) = self.workspace.take() {
            let _ = dir.keep();
        }
        let result = check(app, &self.version).and_then(|()| {
            if rollback {
                fs::remove_file(&path)?;
            } else {
                let next = Receipt {
                    installed: self.version.clone(),
                    previous: self.current.clone(),
                    folder: folder.clone(),
                    digest: self.old_hash.clone(),
                };
                project::save_json(&path, &next).map_err(|_| Error::Storage)?;
            }
            Ok(())
        });
        if let Err(error) = result {
            swap(app, &self.candidate)?;
            if !rollback {
                let _ = remove_copy(
                    app,
                    &Receipt {
                        installed: self.current,
                        previous: self.version,
                        folder,
                        digest: self.new_hash,
                    },
                );
            }
            return Err(error);
        }
        if rollback {
            let _ = remove_copy(
                app,
                &Receipt {
                    installed: self.version,
                    previous: self.current,
                    folder,
                    digest: self.old_hash,
                },
            );
        } else if let Some(receipt) = old {
            let _ = remove_copy(app, &receipt);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
