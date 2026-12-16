//! A second process runs this test binary as a disposable signed Mac app.
//! The updater is the unmodified production helper built by Cargo.
#![cfg(target_os = "macos")]

use anyhow::{Result, ensure};
use module_manager::{
    Error, Manager,
    self_update::{self, Operation},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const ROLE: &str = "CUTROOM_TEST_HANDOFF_ROLE";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const PREVIOUS: &str = "0.0.1";
const HELPER: &str = env!("CARGO_BIN_EXE_cutroom-updater");

// Independent encoding of the pre-existing installation receipt.
fn hash_tree(path: &Path) -> Result<String> {
    fn add(path: &Path, hash: &mut Sha256) -> Result<()> {
        let stat = path.symlink_metadata()?;
        if stat.is_dir() {
            let mut files = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
            files.sort_by_key(|f| f.file_name());
            hash.update(b"D");
            hash.update((files.len() as u64).to_le_bytes());
            for file in files {
                let name = file.file_name();
                let bytes = name.as_encoded_bytes();
                hash.update((bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
                add(&file.path(), hash)?;
            }
        } else {
            ensure!(stat.is_file());
            hash.update(b"F");
            hash.update(stat.len().to_le_bytes());
            io::copy(&mut File::open(path)?, hash)?;
        }
        Ok(())
    }
    let mut sha = Sha256::new();
    add(path, &mut sha)?;
    Ok(hex::encode(sha.finalize()))
}

fn bundle(location: &Path, version: &str, executable: &Path) -> Result<PathBuf> {
    let name = &project::BRAND.name;
    let app = location.join(format!("{name}.app"));
    let bin = app.join("Contents/MacOS");
    let resources = app.join("Contents/Resources");
    fs::create_dir_all(&bin)?;
    fs::create_dir_all(&resources)?;
    fs::write(resources.join("branding.toml"), "")?;
    fs::write(
        app.join("Contents/Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>studio.cutroom.desktop</string>
<key>CFBundleName</key><string>{name}</string>
<key>CFBundleExecutable</key><string>{name}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>{version}</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
</dict></plist>"#
        ),
    )?;
    fs::copy(executable, bin.join(name))?;
    fs::copy(HELPER, bin.join("cutroom-updater"))?;
    ensure!(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--deep", "--sign", "-"])
            .arg(&app)
            .status()?
            .success()
    );
    Ok(app)
}

fn await_condition(test: impl Fn() -> bool) -> Result<()> {
    let start = Instant::now();
    while !test() {
        ensure!(
            start.elapsed() < Duration::from_secs(30),
            "updater timed out"
        );
        thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}

fn parent(role: &str) -> Result<()> {
    let executable = std::env::current_exe()?;
    let app = executable.ancestors().nth(3).unwrap();
    let before = hash_tree(app)?;
    let manager = Manager::standard();
    let rollback = self_update::availability(&manager).rollback.unwrap();
    assert_eq!(rollback.version().to_string(), PREVIOUS);
    let permit = self_update::prepare(rollback.clone())?;
    assert!(matches!(
        self_update::prepare(rollback),
        Err(Error::UpdateInUse)
    ));
    match role {
        "cancel" => drop(permit),
        "commit" => permit.commit()?,
        _ => anyhow::bail!("bad role"),
    }
    // Even a committed update must wait until the application actually exits.
    thread::sleep(Duration::from_millis(350));
    assert_eq!(hash_tree(app)?, before);
    assert!(!manager.home.root.join("updates/last-result").exists());
    Ok(())
}

#[test]
fn self_update_requires_the_real_parent_and_a_clean_committed_exit() -> Result<()> {
    if let Ok(role) = std::env::var(ROLE) {
        // Never recursively run a test if a failed probe relaunches the fixture.
        ensure!(std::env::args().any(|a| a == "--exact"));
        return parent(&role);
    }
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let suite = root.join("Disposable apps");
    let profile = root.join("Private profile");
    let updates = profile.join("updates");
    fs::create_dir_all(&updates)?;
    let folder = ".cutroom-backup-0123456789abcdef";
    let saved = bundle(&suite.join(folder), PREVIOUS, Path::new("/usr/bin/true"))?;
    let app = bundle(&suite, VERSION, &std::env::current_exe()?)?;
    let program = app.join("Contents/MacOS").join(&project::BRAND.name);
    let before = hash_tree(&app)?;
    let after = hash_tree(&saved)?;
    let id = hex::encode(Sha256::digest(app.as_os_str().as_encoded_bytes()));
    let receipt = updates.join(format!("rollback-{id}.json"));
    fs::write(
        &receipt,
        serde_json::to_vec(&json!({"installed":VERSION,
        "previous":PREVIOUS,"folder":folder,"digest":after}))?,
    )?;

    // The test runner has the correct PID but is not the installed executable.
    // A forged request must be rejected before the helper announces readiness.
    let mut impostor = Command::new(HELPER)
        .env("CUTROOM_DATA_DIR", &profile)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let op = Operation::Rollback {
        version: PREVIOUS.parse()?,
    };
    writeln!(
        impostor.stdin.take().unwrap(),
        "{}",
        json!({
            "program":program, "parent":std::process::id(), "op":op
        })
    )?;
    let output = impostor.wait_with_output()?;
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"unsafe\n");
    for role in ["cancel", "commit"] {
        let result = Command::new(&program)
            .env(ROLE, role)
            .env("CUTROOM_DATA_DIR", &profile)
            .args([
                "--exact",
                "self_update_requires_the_real_parent_and_a_clean_committed_exit",
            ])
            .status()?;
        ensure!(result.success());
        if role == "cancel" {
            await_condition(|| {
                File::open(updates.join("updater.lock")).is_ok_and(|f| f.try_lock().is_ok())
            })?;
            assert!(receipt.is_file());
            assert!(!updates.join("last-result").exists());
            assert_eq!(hash_tree(&app)?, before);
            assert_eq!(hash_tree(&saved)?, after);
        }
    }
    await_condition(|| updates.join("last-result").exists())?;
    assert_eq!(fs::read(updates.join("last-result"))?, b"restored");
    assert_eq!(hash_tree(&app)?, after);
    assert!(!receipt.exists());
    assert!(!suite.join(folder).exists());
    Ok(())
}
