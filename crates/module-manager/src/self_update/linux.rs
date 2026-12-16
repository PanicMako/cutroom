//! AppImage owns its file. Distro packages and Flatpak remain system-managed.
pub(super) use super::exchange::{parent, previous, stage, wait};
use super::*;
use std::os::unix::fs::PermissionsExt;
pub(super) const FORMAT: &str = "AppImage";
pub(super) fn parent_path(pid: u32) -> Result<PathBuf> {
    Ok(fs::read_link(format!("/proc/{pid}/exe"))?)
}
pub(super) fn launch(app: &Path) -> PathBuf {
    app.to_owned()
}
pub(super) fn clean_environment(command: &mut Command) {
    for k in [
        "APPDIR",
        "APPIMAGE",
        "OWD",
        "ARGV0",
        "LD_LIBRARY_PATH",
        "LD_PRELOAD",
    ] {
        command.env_remove(k);
    }
}

pub(super) fn helper(path: &Path) -> Result<(Command, Option<tempfile::TempDir>)> {
    // The runtime unmounts APPDIR when the shell exits. Execute a private
    // copy which the parent can safely unlink once the child starts.
    let tmp = tempfile::tempdir()?;
    let copied = tmp.path().join("updater");
    fs::copy(path, &copied)?;
    Ok((project::worker_command(&copied), Some(tmp)))
}

pub(super) fn installed(program: &Path) -> Result<PathBuf> {
    let variable = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .ok_or(Error::Location)
    };
    let mount = variable("APPDIR")?.canonicalize()?;
    let image = variable("APPIMAGE")?;
    if program != mount.join("usr/lib/cutroom/bin").join(&project::BRAND.name)
        || !image.is_absolute()
        || image.canonicalize()? != image
        || !image.symlink_metadata()?.is_file()
    {
        return Err(Error::Location);
    }
    check_image(&image)?;
    Ok(image)
}
fn check_image(image: &Path) -> Result<()> {
    let mut header = [0u8; 11];
    File::open(image)?.read_exact(&mut header)?;
    if &header[8..11] != b"AI\x02" {
        return Err(Error::UnsafeUpdate);
    }
    crate::verify_executable(image, &platform())
}
pub(super) fn validate(original: &Path, candidate: &Path, _: &Version) -> Result<()> {
    check_image(original)?;
    check_image(candidate)
}
pub(super) fn extract(
    manager: &Manager,
    offer: &Installer,
    _: &Path,
    destination: &Path,
) -> Result<()> {
    copy_checked(manager, offer, destination)?;
    fs::set_permissions(destination, fs::Permissions::from_mode(0o755))?;
    Ok(())
}
