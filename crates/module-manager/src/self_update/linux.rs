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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, SeekFrom};

    // A disposable native launcher for tests without a release package. Match
    // the type-2 identification bytes in the ELF padding and implement only
    // the versioned health check. No AppImage runtime or FUSE is needed.
    fn test_launcher(file: &Path, version: &Version) -> anyhow::Result<()> {
        let source = file.with_extension("rs");
        fs::write(
            &source,
            format!(
                r#"
            fn main() {{
                assert_eq!(std::env::args().skip(1).collect::<Vec<_>>(),
                           ["--update-health", "{version}"]);
            }}
        "#
            ),
        )?;
        assert!(
            Command::new("rustc")
                .args(["--crate-name", "test_launcher", "-C", "strip=symbols"])
                .arg(source)
                .arg("-o")
                .arg(file)
                .status()?
                .success()
        );
        let mut binary = File::options().write(true).open(file)?;
        binary.seek(SeekFrom::Start(8))?;
        binary.write_all(b"AI\x02")?;
        Ok(())
    }

    #[test]
    fn portable_upgrade_checks_health_and_restores_the_exact_previous_file() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let old = Version::new(0, 0, 9);
        let new = running_version();
        let app = root.join("Disposable Cutroom.AppImage");
        test_launcher(&app, &old)?;
        let before = digest(&app)?;
        probe(&app, &old)?;
        assert_eq!(probe(&app, &new), Err(Error::UnsafeUpdate));
        let media = root.join("project.mov");
        fs::write(&media, b"keep")?;
        // A signed offer whose binary reports the wrong version must be
        // automatically reversed, with no leftover rollback receipt.
        let (manager, bad) = super::super::tests::fixture(&root, &app, &new)?;
        assert_eq!(
            stage(&manager, &app, &bad, &old)?.activate(&manager, &app),
            Err(Error::UnsafeUpdate)
        );
        assert_eq!(digest(&app)?, before);
        assert!(previous(&manager, &app, &new).is_err());

        let image = if let Some(path) = std::env::var_os("CUTROOM_TEST_APPIMAGE") {
            let file = PathBuf::from(path).canonicalize()?;
            println!("Verifying the packaged AppImage at {}", file.display());
            file
        } else {
            let file = root.join("candidate.AppImage");
            test_launcher(&file, &new)?;
            file
        };
        let (manager, op) = super::super::tests::fixture(&root, &image, &new)?;
        let pending = stage(&manager, &app, &op, &old)?;
        assert_eq!(digest(&app)?, before);
        pending.activate(&manager, &app)?;
        assert_eq!(digest(&app)?, digest(&image)?);
        assert_eq!(previous(&manager, &app, &new)?, old);
        let rollback = Operation::Rollback { version: old };
        stage(&manager, &app, &rollback, &new)?.activate(&manager, &app)?;
        assert_eq!(digest(&app)?, before);
        assert!(previous(&manager, &app, &new).is_err());
        assert_eq!(fs::read(media)?, b"keep");
        println!(
            "Verified failed-start recovery, upgrade and exact rollback to the test launcher."
        );
        Ok(())
    }
}
