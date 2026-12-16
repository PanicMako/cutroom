//! Drive the real store in a native window, with a private signed loopback
//! distribution and two integration revisions of the same pinned Sound binaries. No publisher secret is retained.
use super::*;
use serde_json::Value;

pub(super) struct SlowFirstDownload {
    pub file: File,
    pub remaining: Option<usize>,
}

impl Read for SlowFirstDownload {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.remaining == Some(0) {
            // Simulate a slow link after a real prefix of the archive. The
            // shell must be able to paint progress and queue a cancellation.
            thread::sleep(Duration::from_millis(2500));
            self.remaining = None;
        }
        let n = self.file.read(buf)?;
        if let Some(left) = self.remaining.as_mut() {
            *left = left.saturating_sub(n);
        }
        Ok(n)
    }
}

// Metadata only. No download or execution of any shell installer in this test.
// The separate native updater suite checks real DMGs and process handoff.
fn illustrative_release() -> Result<module_manager::ShellRelease> {
    use module_manager::{Artifact, ShellRelease, TARGETS, installer_formats};
    let mut version: semver::Version = env!("CARGO_PKG_VERSION").parse()?;
    version.patch += 1;
    let artifacts = TARGETS
        .into_iter()
        .map(|target| {
            let formats = installer_formats(target)
                .iter()
                .map(|&format| {
                    let asset = Artifact {
                        url: format!(
                            "https://example.invalid/releases/app-{version}-{target}.{format}"
                        ),
                        size: 408_000_000,
                        sha256: "c".repeat(64),
                    };
                    (format.to_string(), asset)
                })
                .collect();
            (target.to_string(), formats)
        })
        .collect();
    Ok(ShellRelease { version, artifacts })
}

pub fn check() -> Result<()> {
    let dir = ui::fresh("store-check")?;
    let temp = tempfile::tempdir_in(&dir)?;
    let profile = temp.path().join("private profile");
    let defaults = temp.path().join("default modules");
    ui::default_bundle(&defaults, true)?;
    let site = temp.path().join("publisher");
    fs::create_dir(&site)?;
    let keys = KeyPair::generate_unencrypted_keypair()?;
    let key = keys.pk.to_base64();
    let old = module_manager::pins().bundle_revision;
    let src = root().join("third_party/bin");
    let modules = [old, old + 1]
        .map(|rev| bundle::manifest(APP, rev, &site, &src, None))
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    let size = modules[1].artifacts[&platform()].size;
    let shell = illustrative_release()?;
    let title = format!("{} {} is available", project::BRAND.name, shell.version);
    let catalog = Catalog {
        schema: 1,
        revision: 19,
        modules,
        shell: Some(shell),
    };
    bundle::write_catalog(&site, &catalog, &keys)?;
    let manager = Manager::new(
        ModuleHome::with_bundle(&profile, &defaults),
        Some(Repository::local(&site.join("index.json"), &key)?),
    );
    let initial = build_version(APP, old);
    let next = build_version(APP, old + 1);
    manager.apply(APP, InstallVersion(initial.clone()))?;
    let editor = manager
        .home
        .resolve(APP, false)
        .context("Missing original editor")?;
    let original = media_brain::hash(&editor)?;
    let source = profile.join("keep.cutroom/media/original.wav");
    fs::create_dir_all(source.parent().unwrap())?;
    fs::write(&source, b"preserve this project and original media")?;
    let project_hash = media_brain::hash(&source)?;
    let mirror = Mirror::with_delay(site, true)?;
    // The trust root is compiled into this test build. There is deliberately
    // no runtime switch to substitute a key in the shipping shell.
    ensure!(
        Command::new("cargo")
            .args([
                "build",
                "--locked",
                "--release",
                "-p",
                "shell",
                "--features",
                "gpu-tests,translations"
            ])
            .env("CUTROOM_INDEX_PUBLIC_KEY", &key)
            .env_remove("CUTROOM_INDEX_URL")
            .status()?
            .success(),
        "Could not build the diagnostic shell"
    );
    println!("Native signed store in {}", dir.display());
    ui::run(
        Command::new(ui::executable("shell"))
            .args(ui::review_args())
            .args(["--on-demand", "--default-check"])
            .arg(&dir)
            .env("CUTROOM_NATIVE_TEST", "1")
            .env("CUTROOM_CHECK_STORE", "1")
            .env("CUTROOM_DATA_DIR", &profile)
            .env("CUTROOM_MODULE_DIR", &defaults)
            .env("CUTROOM_INDEX_URL", format!("{}/index.json", mirror.base))
            .env_remove("CUTROOM_MANAGED_ONLY")
            .env_remove("CUTROOM_VERIFY_OFFLINE_STORE")
            .env_remove("CUTROOM_CLI_DIR")
            .env_remove("CUTROOM_CHECK_ACP"),
        150,
    )?;
    let report: Value = serde_json::from_reader(File::open(dir.join("smoke.json"))?)?;
    ensure!(
        report["error"].is_null(),
        "Signed store: {}",
        report["error"]
    );
    let shots = &report["shots"];
    for (name, version, labels) in [
        ("available", Some(&initial), &["Update", "Latest"][..]),
        ("progress", Some(&initial), &["Stop download"][..]),
        (
            "cancelled",
            Some(&initial),
            &["Sound download stopped. Your installation is unchanged."][..],
        ),
        ("updated", Some(&next), &["Roll back", "Delete"][..]),
        ("rolled-back", Some(&initial), &["Roll back", "Update"][..]),
        (
            "delete-sound",
            Some(&initial),
            &["Uninstall Sound?", "Confirm uninstall"][..],
        ),
        ("removed", None, &["Removed", "Reinstall"][..]),
        ("reinstalled", Some(&initial), &["Installed", "Delete"][..]),
    ] {
        let shot = &shots[name];
        let image = image::open(dir.join(format!("{name}.png")))?.to_rgb8();
        ensure!(
            shot["native"] == true
                && shot["modal"] == "Store"
                && shot["light"] == ui::light_review()
                && shot["catalog_revision"] == 19,
            "Wrong window, theme or signed catalog in {name}"
        );
        ensure!(
            shot["available"]
                == if version.is_some() {
                    json!([0, 1, 2, 4])
                } else {
                    json!([0, 1, 2])
                },
            "Unexpected workspace visibility in {name}"
        );
        let row = &shot["inventory"]["sound"];
        ensure!(
            row["version"] == json!(version) && row["enabled"] == version.is_some(),
            "Wrong active version in {name}: {row}"
        );
        for text in labels {
            ensure!(
                ui::has_label(shot, &image, text),
                "Missing {text} in {name}"
            );
        }
        if name != "delete-sound" {
            ensure!(
                ui::has_label(shot, &image, &next.to_string()),
                "The signed offer is absent in {name}"
            );
            if let Some(v) = version {
                ensure!(
                    ui::has_label(shot, &image, &v.to_string()),
                    "No displayed active version in {name}"
                );
            }
        }
    }
    let offer = &shots["release-offer"];
    let image = image::open(dir.join("release-offer.png"))?.to_rgb8();
    ensure!(
        offer["native"] == true
            && offer["light"] == ui::light_review()
            && offer["modal"] == "Store"
            && offer["catalog_revision"] == 19,
        "Missing native update panel"
    );
    for label in [
        "Signature verified",
        "Editor updates",
        "Update",
        &title,
        &format!("{initial}  →  {next}"),
    ] {
        ensure!(
            ui::has_label(offer, &image, label),
            "Missing signed offer {label}"
        );
    }
    for format in module_manager::installer_formats(&platform())
        .iter()
        .filter(|&&f| f != "json")
    {
        let display = match *format {
            "dmg" => "DMG",
            "msi" => "MSI",
            "flatpak" => "Flatpak",
            value => value,
        };
        ensure!(
            ui::has_label(offer, &image, &format!("Download {display}  ·  408.0 MB")),
            "The native {format} offer was missing"
        );
    }
    let progress = &shots["progress"];
    ensure!(
        progress["task"] == "Install"
            && progress["labels"]
                .as_array()
                .is_some_and(
                    |labels| labels.iter().any(|v| v["text"].as_str().is_some_and(|s| s
                        .contains(" of ")
                        && s.ends_with('%')
                        && !s.ends_with(" 0%")
                        && !s.ends_with(" 100%")))
                ),
        "No intermediate transfer count in the window"
    );
    ensure!(
        shots["updated"]["inventory"]["sound"]["previous"] == json!(initial)
            && shots["rolled-back"]["inventory"]["sound"]["previous"] == json!(next)
            && shots["removed"]["inventory"]["sound"]["managed_bytes"] == 0
            && shots["reinstalled"]["inventory"]["sound"]["managed_bytes"]
                .as_u64()
                .unwrap_or(0)
                > 0,
        "Rollback or disk usage was inconsistent"
    );
    let restored = manager.status(APP)?;
    ensure!(
        restored.enabled
            && restored.version == Some(initial)
            && restored.previous.is_none()
            && media_brain::hash(&editor)? == original
            && media_brain::hash(&source)? == project_hash
            && mirror.downloads.load(Ordering::SeqCst) == 3,
        "The original working installation and project were not recovered"
    );
    println!(
        "Native transfer of {size} bytes · canceled once, updated, rolled back, deleted and reinstalled · project unchanged"
    );
    Ok(())
}
