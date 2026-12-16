//! Install an authenticated DMG without Finder, AppleScript or a shell.
pub(super) use super::exchange::{parent, previous, stage, wait};
use super::*;
use std::os::unix::ffi::OsStrExt;
pub(super) const FORMAT: &str = "dmg";

pub(super) fn parent_path(pid: u32) -> Result<PathBuf> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is writable for exactly the requested number of bytes.
    let len =
        unsafe { libc::proc_pidpath(pid as i32, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    if len <= 0 {
        return Err(Error::UnsafeUpdate);
    }
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(
        &buffer[..len as usize],
    )))
}

pub(super) fn helper(path: &Path) -> Result<(Command, Option<tempfile::TempDir>)> {
    Ok((project::worker_command(path), None))
}
pub(super) fn clean_environment(_: &mut Command) {}

pub(super) fn launch(app: &Path) -> PathBuf {
    app.join("Contents/MacOS").join(&project::BRAND.name)
}

pub(super) fn installed(program: &Path) -> Result<PathBuf> {
    let app = program.ancestors().nth(3).ok_or(Error::Location)?;
    if app.extension().is_none_or(|e| e != "app")
        || launch(app) != program
        || app.canonicalize()? != app
        || app.starts_with("/Volumes")
        || app
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
        || !app.join("Contents/MacOS/cutroom-updater").is_file()
    {
        return Err(Error::Location);
    }
    Ok(app.to_owned())
}

fn checked(command: &mut Command) -> Result<std::process::Output> {
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(Error::UnsafeUpdate)
    }
}

fn plist(app: &Path, key: &str) -> Result<String> {
    let result = checked(
        Command::new("/usr/bin/plutil")
            .args(["-extract", key, "raw", "-o", "-"])
            .arg(app.join("Contents/Info.plist")),
    )?;
    Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn identity(app: &Path) -> Result<String> {
    if plist(app, "CFBundleIdentifier")? != "studio.cutroom.desktop"
        || plist(app, "CFBundleExecutable")? != project::BRAND.name
        || !launch(app).symlink_metadata()?.is_file()
    {
        return Err(Error::UnsafeUpdate);
    }
    checked(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(app),
    )?;
    let result = checked(
        Command::new("/usr/bin/codesign")
            .args(["-d", "--verbose=4"])
            .arg(app),
    )?;
    let text = String::from_utf8_lossy(&result.stderr);
    text.lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="))
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .ok_or(Error::UnsafeUpdate)
}

pub(super) fn validate(installed: &Path, candidate: &Path, version: &Version) -> Result<()> {
    if identity(installed)? != identity(candidate)?
        || plist(candidate, "CFBundleShortVersionString")? != version.to_string()
        || plist(candidate, "CFBundleVersion")? != version.to_string()
    {
        return Err(Error::UnsafeUpdate);
    }
    crate::verify_executable(&launch(candidate), &platform())?;
    Ok(())
}

pub(super) fn extract(
    manager: &Manager,
    offer: &Installer,
    installed: &Path,
    destination: &Path,
) -> Result<()> {
    let private = tempfile::tempdir_in(updates(manager))?;
    let image = private.path().join("release.dmg");
    copy_checked(manager, offer, &image)?;
    mount_and_copy(&image, installed, destination, &offer.version)
}

fn mount_and_copy(
    image: &Path,
    installed: &Path,
    destination: &Path,
    version: &Version,
) -> Result<()> {
    let mount = tempfile::tempdir()?;
    let tool = "/usr/bin/hdiutil";
    checked(
        Command::new(tool)
            .args([
                "attach",
                "-readonly",
                "-nobrowse",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(mount.path())
            .arg(image),
    )?;
    let result = (|| {
        let source = mount.path().join(format!("{}.app", project::BRAND.name));
        if !source.symlink_metadata()?.is_dir() {
            return Err(Error::UnsafeUpdate);
        }
        validate(installed, &source, version)?;
        checked(Command::new("/usr/bin/ditto").arg(&source).arg(destination))?;
        Ok(())
    })();
    if checked(Command::new(tool).arg("detach").arg(mount.path())).is_err() {
        checked(
            Command::new(tool)
                .args(["detach", "-force"])
                .arg(mount.path()),
        )?;
    }
    result
}

#[cfg(test)]
#[path = "native_tests.rs"]
mod disk_image;
