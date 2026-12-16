//! Exercise actual ad hoc signatures, a read-only DMG and atomic name
//! exchange. All installation paths belong to this test's private directory.
use super::*;

fn bundled(root: &Path, version: &Version, success: bool) -> anyhow::Result<PathBuf> {
    let app = root.join(format!("{}.app", project::BRAND.name));
    let contents = app.join("Contents");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir_all(contents.join("Resources"))?;
    fs::write(
        contents.join("Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>studio.cutroom.desktop</string>
<key>CFBundleName</key><string>{0}</string>
<key>CFBundleExecutable</key><string>{0}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>{1}</string>
<key>CFBundleVersion</key><string>{1}</string>
</dict></plist>"#,
            project::BRAND.name,
            version
        ),
    )?;
    fs::copy(
        if success {
            "/usr/bin/true"
        } else {
            "/usr/bin/false"
        },
        launch(&app),
    )?;
    fs::write(contents.join("Resources/installed"), version.to_string())?;
    checked(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app),
    )?;
    Ok(app)
}

fn image(root: &Path, version: &Version, success: bool) -> anyhow::Result<PathBuf> {
    let source = root.join("Volume");
    bundled(&source, version, success)?;
    let dmg = root.join("Test Image.dmg");
    checked(
        Command::new("/usr/bin/hdiutil")
            .args([
                "create",
                "-quiet",
                "-volname",
                "Update Test",
                "-fs",
                "HFS+",
                "-format",
                "UDZO",
                "-srcfolder",
            ])
            .arg(&source)
            .arg(&dmg),
    )?;
    Ok(dmg)
}

#[test]
fn installs_verified_disk_image_and_rolls_back_at_the_same_path() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let folder = tmp.path().canonicalize()?;
    let old = Version::new(0, 0, 9);
    let new = running_version();
    let app = bundled(&folder.join("Disposable Applications"), &old, true)?;
    let old_hash = digest(&app)?;
    let file = if let Some(path) = std::env::var_os("CUTROOM_TEST_DMG") {
        let file = PathBuf::from(path).canonicalize()?;
        println!("Verifying the production package at {}", file.display());
        file
    } else {
        image(&folder, &new, true)?
    };
    let (manager, install) = crate::self_update::tests::fixture(&folder, &file, &new)?;
    let media = folder.join("untouched.mov");
    fs::write(&media, b"original project")?;
    let pending = stage(&manager, &app, &install, &old)?;
    assert_eq!(digest(&app)?, old_hash);
    pending.activate(&manager, &app)?;
    assert_eq!(plist(&app, "CFBundleShortVersionString")?, new.to_string());
    assert_eq!(previous(&manager, &app, &new)?, old);
    assert_ne!(digest(&app)?, old_hash);
    println!(
        "Verified installer, signed bundle identity, version, native health and rollback copy."
    );
    let rollback = Operation::Rollback { version: old };
    stage(&manager, &app, &rollback, &new)?.activate(&manager, &app)?;
    assert_eq!(digest(&app)?, old_hash);
    assert!(previous(&manager, &app, &new).is_err());
    assert_eq!(fs::read(media)?, b"original project");
    assert_eq!(fs::read_dir(app.parent().unwrap())?.count(), 1);
    println!("Restored the exact previous bundle, removed the backup and preserved project data.");
    Ok(())
}

#[test]
fn a_broken_but_correctly_signed_mac_app_is_automatically_reverted() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let folder = tmp.path().canonicalize()?;
    let old = Version::new(0, 0, 9);
    let new = running_version();
    let app = bundled(&folder.join("Apps"), &old, true)?;
    let old_hash = digest(&app)?;
    let file = image(&folder, &new, false)?;
    let (manager, install) = crate::self_update::tests::fixture(&folder, &file, &new)?;
    assert_eq!(
        stage(&manager, &app, &install, &old)?.activate(&manager, &app),
        Err(Error::UnsafeUpdate)
    );
    assert_eq!(digest(&app)?, old_hash);
    assert!(previous(&manager, &app, &new).is_err());
    println!("An unhealthy replacement was reversed. Original bytes recovered.");
    Ok(())
}

#[test]
fn rejects_invalid_native_identity_version_and_modified_resources() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let old = Version::new(1, 0, 0);
    let new = Version::new(2, 0, 0);
    let installed = bundled(&root.join("original"), &old, true)?;
    let candidate = bundled(&root.join("candidate"), &new, true)?;
    validate(&installed, &candidate, &new)?;
    assert_eq!(
        validate(&installed, &candidate, &old),
        Err(Error::UnsafeUpdate)
    );
    fs::write(candidate.join("Contents/Resources/installed"), b"tampered")?;
    assert_eq!(
        validate(&installed, &candidate, &new),
        Err(Error::UnsafeUpdate)
    );
    checked(
        Command::new("/usr/bin/plutil")
            .args([
                "-replace",
                "CFBundleIdentifier",
                "-string",
                "com.example.other",
            ])
            .arg(candidate.join("Contents/Info.plist")),
    )?;
    checked(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(&candidate),
    )?;
    assert_eq!(
        validate(&installed, &candidate, &new),
        Err(Error::UnsafeUpdate)
    );
    Ok(())
}
