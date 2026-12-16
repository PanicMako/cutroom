//! Windows Installer owns the per-machine installation. All invocations
//! use the system msiexec and a fixed argument list, with standard UAC.
use super::*;
use crate::Repository;
use std::{
    ffi::OsString,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        SystemInformation::GetSystemDirectoryW,
        Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            QueryFullProcessImageNameW, WaitForSingleObject,
        },
    },
};
pub(super) const FORMAT: &str = "msi";

fn caller() -> Result<u32> {
    // SAFETY: all handles are checked before converting to a unique owner.
    // The OS fills a PROCESSENTRY32W whose size field is set before use.
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return Err(Error::UnsafeUpdate);
        }
        let snapshot = OwnedHandle::from_raw_handle(h);
        let mut item: PROCESSENTRY32W = std::mem::zeroed();
        item.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snapshot.as_raw_handle(), &mut item);
        while ok != 0 {
            if item.th32ProcessID == std::process::id() {
                return Ok(item.th32ParentProcessID);
            }
            ok = Process32NextW(snapshot.as_raw_handle(), &mut item);
        }
    }
    Err(Error::UnsafeUpdate)
}

pub(super) fn parent(request: &Request) -> Result<OwnedHandle> {
    if caller()? != request.parent {
        return Err(Error::UnsafeUpdate);
    }
    let mut buffer = vec![0u16; 32768];
    let mut length = buffer.len() as u32;
    // SAFETY: request read and wait rights only. The mutable buffer has the
    // claimed capacity in UTF-16 units. The returned handle is closed by Drop.
    let owner = unsafe {
        let h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            request.parent,
        );
        if h.is_null() {
            return Err(Error::UnsafeUpdate);
        }
        let owner = OwnedHandle::from_raw_handle(h);
        if QueryFullProcessImageNameW(h, 0, buffer.as_mut_ptr(), &mut length) == 0 {
            return Err(Error::UnsafeUpdate);
        }
        owner
    };
    if PathBuf::from(OsString::from_wide(&buffer[..length as usize])).canonicalize()?
        != request.program
    {
        return Err(Error::UnsafeUpdate);
    }
    Ok(owner)
}

pub(super) fn wait(owner: OwnedHandle) -> Result<()> {
    // SAFETY: the owning handle remains valid throughout this bounded wait.
    if unsafe { WaitForSingleObject(owner.as_raw_handle(), 90_000) } != WAIT_OBJECT_0 {
        return Err(Error::UpdateInUse);
    }
    Ok(())
}

pub(super) fn installed(program: &Path) -> Result<PathBuf> {
    let folder = program.ancestors().nth(2).ok_or(Error::Location)?;
    if launch(folder) != program
        || program.canonicalize()? != program
        || !folder.join("Resources/branding.toml").is_file()
        || !folder.join("bin/cutroom-updater.exe").is_file()
    {
        return Err(Error::Location);
    }
    Ok(folder.to_owned())
}
pub(super) fn clean_environment(_: &mut Command) {}
pub(super) fn launch(app: &Path) -> PathBuf {
    executable(&app.join("bin"), &project::BRAND.name)
}

pub(super) fn helper(path: &Path) -> Result<(Command, Option<tempfile::TempDir>)> {
    let dir = updates(&Manager::standard()).join("helpers");
    fs::create_dir_all(&dir)?;
    // Windows locks running EXEs. Reap only old private updater copies.
    for item in fs::read_dir(&dir)?.flatten() {
        let path = item.path();
        if path.extension().is_some_and(|s| s == "exe")
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| Uuid::parse_str(s).is_ok())
            && item.file_type()?.is_file()
        {
            let _ = fs::remove_file(path);
        }
    }
    let copy = dir.join(format!("{}.exe", Uuid::new_v4()));
    fs::copy(path, &copy)?;
    if digest(path)? != digest(&copy)? {
        return Err(Error::UnsafeUpdate);
    }
    Ok((project::worker_command(copy), None))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    installed: Version,
    previous: Version,
    id: Uuid,
}

impl Receipt {
    fn folder(&self, manager: &Manager) -> PathBuf {
        updates(manager).join(format!("msi-{}", self.id))
    }
    fn load(manager: &Manager, app: &Path, current: &Version) -> Result<Self> {
        let info: Self = serde_json::from_reader(File::open(receipt_path(manager, app))?)
            .map_err(|_| Error::NoRollback)?;
        if info.installed != *current
            || !info.previous.cmp_precedence(current).is_lt()
            || !info.folder(manager).symlink_metadata()?.is_dir()
        {
            return Err(Error::NoRollback);
        }
        Ok(info)
    }
}
pub(super) fn previous(manager: &Manager, app: &Path, current: &Version) -> Result<Version> {
    Ok(Receipt::load(manager, app, current)?.previous)
}

fn msi(dir: &Path, version: &Version) -> Result<PathBuf> {
    let name = signed::name(version, &platform());
    let path = dir.join(&name);
    signed::verify(
        &path,
        &dir.join(format!("{name}.minisig")),
        Repository::trusted_key(),
        &name,
    )?;
    Ok(path)
}

pub(super) struct Staged {
    receipt: Receipt,
    rollback: bool,
    fresh: Option<tempfile::TempDir>,
}

pub(super) fn stage(
    manager: &Manager,
    app: &Path,
    op: &Operation,
    current: &Version,
) -> Result<Staged> {
    let (receipt, fresh) = match op {
        Operation::Rollback { version } => {
            let saved = Receipt::load(manager, app, current)?;
            if saved.previous != *version {
                return Err(Error::NoRollback);
            }
            (saved, None)
        }
        Operation::Install { version, .. } => {
            let offer = op.authorize(manager, current)?;
            let repository = manager.repository.as_ref().ok_or(Error::Network)?;
            let work = tempfile::tempdir_in(updates(manager))?;
            for v in [current, version] {
                let url = signed::release_url(&offer, v, &manager.target)?;
                let name = signed::name(v, &manager.target);
                let file = work.path().join(&name);
                if v == version {
                    copy_checked(manager, &offer, &file)?;
                } else {
                    let mut source = repository.read(&url)?.take(2 * 1024 * 1024 * 1024u64 + 1);
                    let mut writer = File::create_new(&file)?;
                    io::copy(&mut source, &mut writer)?;
                    writer.sync_all()?;
                }
                let signature = url
                    .join(&format!("{name}.minisig"))
                    .map_err(|_| Error::UnsafeUpdate)?;
                fs::write(
                    work.path().join(format!("{name}.minisig")),
                    repository.bytes(&signature, 65536)?,
                )?;
            }
            (
                Receipt {
                    installed: version.clone(),
                    previous: current.clone(),
                    id: Uuid::new_v4(),
                },
                Some(work),
            )
        }
    };
    let folder = fresh
        .as_ref()
        .map_or_else(|| receipt.folder(manager), |t| t.path().to_owned());
    msi(&folder, &receipt.installed)?;
    msi(&folder, &receipt.previous)?;
    Ok(Staged {
        receipt,
        rollback: op.rollback(),
        fresh,
    })
}

fn installer(arg: &str, path: &Path) -> Result<()> {
    let mut buf = vec![0u16; 32768];
    // SAFETY: the buffer capacity is passed in UTF-16 units.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(Error::Location);
    }
    let system = PathBuf::from(OsString::from_wide(&buf[..n]));
    let exit = project::worker_command(system.join("msiexec.exe"))
        .arg(arg)
        .arg(path)
        .args(["/qb!", "/norestart"])
        .status()?;
    if !exit.success() {
        return Err(Error::UnsafeUpdate);
    }
    Ok(())
}

impl Staged {
    pub(super) fn activate(self, manager: &Manager, app: &Path) -> Result<()> {
        let dir = self.receipt.folder(manager);
        if let Some(work) = self.fresh {
            fs::rename(work.path(), &dir)?;
        }
        let newer = msi(&dir, &self.receipt.installed)?;
        let previous = msi(&dir, &self.receipt.previous)?;
        let program = launch(app);
        let path = receipt_path(manager, app);
        if self.rollback {
            installer("/x", &newer)?;
            if installer("/i", &previous)
                .and_then(|_| probe(&program, &self.receipt.previous))
                .is_err()
            {
                installer("/i", &newer)?;
                return Err(Error::UnsafeUpdate);
            }
            fs::remove_file(path)?;
            let _ = fs::remove_dir_all(dir);
        } else {
            let old = Receipt::load(manager, app, &self.receipt.previous).ok();
            installer("/i", &newer)?;
            if probe(&program, &self.receipt.installed)
                .and_then(|_| project::save_json(&path, &self.receipt).map_err(|_| Error::Storage))
                .is_err()
            {
                installer("/x", &newer)?;
                installer("/i", &previous)?;
                return Err(Error::UnsafeUpdate);
            }
            if let Some(prior) = old {
                let _ = fs::remove_dir_all(prior.folder(manager));
            }
        }
        Ok(())
    }
}
