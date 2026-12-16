use super::*;
use crate::ModuleHome;

fn staged(app: &Path, body: &[u8]) -> anyhow::Result<Staged> {
    let work = tempfile::Builder::new()
        .prefix(".cutroom-backup-")
        .rand_bytes(16)
        .tempdir_in(app.parent().unwrap())?;
    let candidate = work.path().join(app.file_name().unwrap());
    fs::write(&candidate, body)?;
    let old_hash = digest(app)?;
    let new_hash = digest(&candidate)?;
    Ok(Staged {
        workspace: Some(work),
        current: Version::new(1, 0, 0),
        version: Version::new(1, 1, 0),
        candidate,
        old_hash,
        new_hash,
    })
}

#[test]
fn a_veto_changed_payload_or_failed_health_check_never_loses_the_old_app() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let folder = tmp.path().canonicalize()?;
    let manager = Manager::new(ModuleHome::isolated(folder.join("profile")), None);
    fs::create_dir_all(updates(&manager))?;
    let app = folder.join("Cutroom with spaces");
    fs::write(&app, b"old")?;
    let veto = staged(&app, b"new")?;
    let path = veto.candidate.clone();
    drop(veto);
    assert!(!path.exists());
    let changed = staged(&app, b"new")?;
    fs::write(&changed.candidate, b"changed")?;
    assert_eq!(changed.activate(&manager, &app), Err(Error::UnsafeUpdate));
    assert_eq!(fs::read(&app)?, b"old");
    let broken = staged(&app, b"new")?;
    let result = broken.activate_with(&manager, &app, |path, _| {
        assert_eq!(fs::read(path)?, b"new");
        Err(Error::UnsafeUpdate)
    });
    assert_eq!(result, Err(Error::UnsafeUpdate));
    assert_eq!(fs::read(&app)?, b"old");
    assert!(!receipt_path(&manager, &app).exists());
    let good = staged(&app, b"new")?;
    good.activate_with(&manager, &app, |path, _| {
        assert_eq!(fs::read(path)?, b"new");
        Ok(())
    })?;
    let updated = Version::new(1, 1, 0);
    let backup = receipt(&manager, &app, &updated)?;
    let saved = location(&app, &backup.folder)?;
    assert_eq!(fs::read(&app)?, b"new");
    assert_eq!(fs::read(&saved)?, b"old");
    fs::write(&saved, b"tampered")?;
    let op = Operation::Rollback {
        version: backup.previous,
    };
    assert!(matches!(
        stage(&manager, &app, &op, &updated),
        Err(Error::UnsafeUpdate)
    ));
    assert_eq!(fs::read(&app)?, b"new");
    Ok(())
}

#[test]
fn backup_paths_are_private_siblings_not_receipt_supplied_paths() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let app = tmp.path().canonicalize()?.join("Cutroom");
    for bad in [
        ".",
        "../other",
        "/Applications",
        ".cutroom-backup-../../../../else",
        ".cutroom-backup-123",
    ] {
        assert_eq!(location(&app, bad), Err(Error::UnsafeUpdate));
    }
    let sibling = ".cutroom-backup-0123456789abcdef";
    std::os::unix::fs::symlink(tmp.path(), tmp.path().join(sibling))?;
    assert_eq!(location(&app, sibling), Err(Error::UnsafeUpdate));
    Ok(())
}
