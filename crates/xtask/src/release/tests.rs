use super::*;
use minisign::SignatureBox;
use std::io::Write;
use tempfile::TempDir;

fn prior() -> Catalog {
    let modules = APPS
        .iter()
        .map(|&id| {
            let mut m = Manifest::pinned(id, 1);
            m.artifacts.insert(
                TARGETS[0].into(),
                Artifact {
                    url: "development.tar.zst".into(),
                    size: 1,
                    sha256: "a".repeat(64),
                },
            );
            m
        })
        .collect();
    Catalog {
        schema: 1,
        revision: 12,
        modules,
        shell: None,
    }
}

/// Header-only fixtures have no code. This exercises both native program
/// checks on foreign targets without executing any incoming files.
fn program(target: &str) -> [u8; 128] {
    let mut bytes = [0; 128];
    let arm = target.ends_with("aarch64");
    if target.starts_with("macos-") {
        let cpu: u32 = if arm { 0x0100000c } else { 0x01000007 };
        bytes[..4].copy_from_slice(b"\xcf\xfa\xed\xfe");
        bytes[4..8].copy_from_slice(&cpu.to_le_bytes());
        bytes[12] = 2;
    } else if target.starts_with("linux-") {
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        bytes[16] = 3;
        bytes[18] = if arm { 183 } else { 62 };
    } else {
        let cpu: u16 = if arm { 0xaa64 } else { 0x8664 };
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60] = 64;
        bytes[64..68].copy_from_slice(b"PE\0\0");
        bytes[68..70].copy_from_slice(&cpu.to_le_bytes());
        bytes[86] = 2;
        bytes[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
    }
    bytes
}

fn worker(opts: &Options, app: App, target: &str, windows: bool) -> Result<PathBuf> {
    worker_with_inputs(opts, app, target, windows, [target, target])
}
fn worker_with_inputs(
    opts: &Options,
    app: App,
    target: &str,
    windows: bool,
    binaries: [&str; 2],
) -> Result<PathBuf> {
    let mut m = Manifest::pinned(app, module_manager::pins().bundle_revision);
    let filename = format!(
        "{}-{}-{target}.tar.zst",
        app.id(),
        m.version.to_string().replace('+', "_")
    );
    let path = opts.assets.join(&filename);
    let mut archive = tar::Builder::new(zstd::Encoder::new(File::create(&path)?, 1)?);
    let mut add = |name: &str, bytes: &[u8]| -> Result<()> {
        let mut h = tar::Header::new_gnu();
        h.set_size(bytes.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        archive.append_data(&mut h, name, bytes)?;
        Ok(())
    };
    add("module.toml", toml::to_string(&m)?.as_bytes())?;
    for file in [
        "LICENSE-MIT",
        "LICENSE-APACHE",
        "NOTICE",
        "ATTRIBUTION.md",
        &m.icon,
    ] {
        add(file, b"test notice")?;
    }
    for (cli, machine) in [true, false].into_iter().zip(binaries) {
        add(
            &format!("bin/{}", app.executable_for(cli, windows)),
            &program(machine),
        )?;
    }
    archive.into_inner()?.finish()?.flush()?;
    m.artifacts.insert(
        target.into(),
        Artifact {
            url: filename,
            size: path.metadata()?.len(),
            sha256: media_brain::hash(&path)?,
        },
    );
    project::save_json(&opts.assets.join(format!("{}-{target}.json", app.id())), &m)?;
    Ok(path)
}

fn inputs(module: Option<App>) -> Result<(TempDir, Options)> {
    let folder = tempfile::tempdir()?;
    let opts = Options {
        module: module.map(|app| app.id().into()),
        weekly: None,
        previous: None,
        repo: "owner/repository".into(),
        tag: match module {
            Some(m) => format!(
                "module-{}-{}-cutroom.{}",
                m.id(),
                Manifest::pinned(m, 1).upstream.tag,
                module_manager::pins().bundle_revision
            ),
            None => format!("shell-v{}", env!("CARGO_PKG_VERSION")),
        },
        assets: folder.path().join("assets"),
        out: folder.path().join("new"),
    };
    fs::create_dir(&opts.assets)?;
    for target in TARGETS {
        let apps = module.map_or_else(|| vec![App::Video, App::Motion], |m| vec![m]);
        for app in apps {
            worker(&opts, app, target, target.starts_with("windows-"))?;
        }
        if module.is_none() {
            let name = project::BRAND.name.replace(' ', "-");
            let version = env!("CARGO_PKG_VERSION");
            if target.starts_with("windows-") {
                fs::write(
                    opts.assets.join(format!("{name}-{version}-{target}.exe")),
                    program(target),
                )?;
            }
            for format in installer_formats(target) {
                fs::write(
                    opts.assets
                        .join(format!("{name}-{version}-{target}.{format}")),
                    b"test installer",
                )?;
            }
        }
    }
    Ok((folder, opts))
}

#[test]
fn native_matrix_matches_release_targets() -> Result<()> {
    let matrix: serde_json::Value =
        serde_json::from_slice(&fs::read(root().join(".github/matrix.json"))?)?;
    let targets = matrix["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["target"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(targets, TARGETS);
    Ok(())
}

#[test]
fn publisher_checks_each_archive_and_signs_an_installable_feed() -> Result<()> {
    let (_dir, opts) = inputs(Some(App::Video))?;
    let keys = KeyPair::generate_unencrypted_keypair()?;
    sign(&opts, prior(), &keys)?;
    let signed = |file: &str| -> Result<Catalog> {
        Ok(Repository::local(&opts.out.join(file), &keys.pk.to_base64())?.fetch()?)
    };
    let all = signed("index.json")?;
    assert!(all.revision > 12);
    assert_eq!(all.modules.len(), APPS.len());
    let feed = signed("public/index.json")?;
    assert_eq!(feed.modules.len(), 1);
    assert_eq!(feed.modules[0].artifacts.len(), 6);
    for (target, art) in &feed.modules[0].artifacts {
        let name = art.url.split('/').next_back().unwrap();
        assert!(art.url.contains("/releases/download/module-video-v"));
        assert!(art.url.contains(&format!("/{}/", opts.tag)));
        assert!(name.contains(target));
        let sig = SignatureBox::from_file(opts.out.join(format!("signatures/{name}.minisig")))?;
        minisign::verify(
            &keys.pk,
            &sig,
            File::open(opts.assets.join(name))?,
            true,
            false,
            false,
        )?;
        assert!(
            minisign::verify(
                &keys.pk,
                &sig,
                std::io::Cursor::new(b"changed"),
                true,
                false,
                false
            )
            .is_err()
        );
    }
    assert!(
        prepare(&opts, all, 1).is_err(),
        "Already published versions must stay immutable"
    );
    Ok(())
}

#[test]
fn integration_rebuild_keeps_the_old_download_at_the_same_upstream_pin() -> Result<()> {
    let app = App::Video;
    let (_dir, mut opts) = inputs(Some(app))?;
    let current = module_manager::pins().bundle_revision;
    let mut before = prior();
    let previous = before.modules.iter_mut().find(|m| m.id == app).unwrap();
    let old_tag = format!("module-video-{}-cutroom.1", previous.upstream.tag);
    let old_url =
        format!("https://github.com/owner/repository/releases/download/{old_tag}/old.tar.zst");
    previous
        .artifacts
        .get_mut(TARGETS[0])
        .unwrap()
        .url
        .clone_from(&old_url);
    let old_version = previous.version.clone();
    let (_, feed, _) = prepare(&opts, before.clone(), 20)?;
    let api = module_manager::pins().shell_api.parse()?;
    let older = feed.select(app, Some(&old_version), &api, TARGETS[0])?;
    let latest = feed.select(app, None, &api, TARGETS[0])?;
    assert_eq!(older.upstream, latest.upstream);
    assert_eq!(older.artifacts[TARGETS[0]].url, old_url);
    assert_eq!(latest.version, module_manager::build_version(app, current));
    assert!(latest.version > older.version);
    assert!(
        latest.artifacts[TARGETS[0]]
            .url
            .contains(&format!("/{}/", opts.tag))
    );
    opts.tag = old_tag;
    assert!(prepare(&opts, before, 20).is_err());
    Ok(())
}

#[test]
fn valid_digests_cannot_hide_a_wrong_cpu_in_either_program() -> Result<()> {
    let (_dir, opts) = inputs(Some(App::Sound))?;
    let (pairs, unpaired) = TARGETS.as_chunks::<2>();
    assert!(unpaired.is_empty());
    for &[target, wrong] in pairs {
        let windows = target.starts_with("windows-");
        for binaries in [[target, wrong], [wrong, target]] {
            worker_with_inputs(&opts, App::Sound, target, windows, binaries)?;
            let err = prepare(&opts, prior(), 10).unwrap_err();
            assert_eq!(
                err.downcast_ref::<module_manager::Error>(),
                Some(&module_manager::Error::Target)
            );
            assert!(!opts.out.exists());
        }
        worker(&opts, App::Sound, target, windows)?;
        assert!(prepare(&opts, prior(), 10).is_ok());
    }
    Ok(())
}

#[test]
fn corrupt_missing_wrong_platform_and_stale_metadata_cannot_be_promoted() -> Result<()> {
    let (_dir, mut opts) = inputs(Some(App::Photo))?;
    let target = "windows-aarch64";
    let archive = worker(&opts, App::Photo, target, true)?;
    fs::write(&archive, b"changed")?;
    assert!(prepare(&opts, prior(), 10).is_err());
    fs::remove_file(&archive)?;
    assert!(prepare(&opts, prior(), 10).is_err());
    worker(&opts, App::Photo, target, false)?;
    assert!(
        prepare(&opts, prior(), 10).is_err(),
        "Unix names must fail on Windows"
    );
    worker(&opts, App::Photo, target, true)?;
    let path = opts.assets.join(format!("photo-{target}.json"));
    let mut part: Manifest = serde_json::from_slice(&fs::read(&path)?)?;
    part.upstream.commit = "1".repeat(40);
    project::save_json(&path, &part)?;
    assert!(prepare(&opts, prior(), 10).is_err());
    worker(&opts, App::Photo, target, true)?;
    assert_eq!(prepare(&opts, prior(), 10)?.0.revision, 13);
    opts.tag.push_str("-other");
    assert!(prepare(&opts, prior(), 10).is_err());
    assert!(!opts.out.exists());
    Ok(())
}

#[test]
fn shell_release_needs_every_format_and_preserves_published_modules() -> Result<()> {
    let (_dir, module) = inputs(Some(App::Sound))?;
    let (existing, _, _) = prepare(&module, prior(), 13)?;
    let (_dir2, shell) = inputs(None)?;
    let keys = KeyPair::generate_unencrypted_keypair()?;
    sign(&shell, existing.clone(), &keys)?;
    let feed =
        Repository::local(&shell.out.join("public/index.json"), &keys.pk.to_base64())?.fetch()?;
    assert_eq!(feed.modules.len(), 3);
    let release = feed.shell.as_ref().unwrap();
    assert_eq!(release.artifacts.len(), 6);
    assert_eq!(release.artifacts["linux-aarch64"].len(), 4);
    assert_eq!(
        release.artifacts.values().map(BTreeMap::len).sum::<usize>(),
        12
    );
    let uploads: Vec<String> = serde_json::from_slice(&fs::read(shell.out.join("upload.json"))?)?;
    for (arch, other) in [("x86_64", "aarch64"), ("aarch64", "x86_64")] {
        let target = format!("windows-{arch}");
        let formats = &release.artifacts[&target];
        assert_eq!(formats.len(), 1);
        let msi = formats["msi"].url.split('/').next_back().unwrap();
        let setup = format!("{}.exe", msi.strip_suffix(".msi").unwrap());
        assert!(uploads.contains(&setup));
        let path = shell.assets.join(&setup);
        let sig = SignatureBox::from_file(shell.out.join(format!("signatures/{setup}.minisig")))?;
        minisign::verify(&keys.pk, &sig, File::open(&path)?, true, false, false)?;
        fs::remove_file(&path)?;
        assert!(prepare(&shell, existing.clone(), 20).is_err());
        fs::write(&path, program(&format!("windows-{other}")))?;
        assert!(prepare(&shell, existing.clone(), 20).is_err());
        fs::write(&path, program(&target))?;
        prepare(&shell, existing.clone(), 20)?;
    }
    let flatpak = &release.artifacts["linux-x86_64"]["flatpak"];
    fs::remove_file(
        shell
            .assets
            .join(flatpak.url.split('/').next_back().unwrap()),
    )?;
    assert!(prepare(&shell, existing, 20).is_err());
    Ok(())
}

#[test]
fn weekly_matrix_is_one_signed_transaction_and_keeps_immutable_downloads() -> Result<()> {
    let (_dir, mut opts) = inputs(Some(App::Video))?;
    opts.module = None;
    opts.weekly = Some("404-1".into());
    opts.tag = batch_tag("404-1")?;
    assert!(batch_tag("main").is_err());
    let keys = KeyPair::generate_unencrypted_keypair()?;
    for app in APPS {
        for target in TARGETS {
            worker(&opts, app, target, target.starts_with("windows-"))?;
        }
    }
    let (_shell_dir, shell_opts) = inputs(None)?;
    let (baseline, _, _) = prepare(&shell_opts, prior(), 100)?;
    let old = baseline
        .modules
        .iter()
        .find(|m| m.id == App::Video)
        .unwrap()
        .clone();
    let missing = opts.assets.join("animation-windows-aarch64.json");
    fs::remove_file(missing)?;
    assert!(sign(&opts, baseline.clone(), &keys).is_err());
    assert!(!opts.out.exists());
    worker(&opts, App::Animation, "windows-aarch64", true)?;
    sign(&opts, baseline.clone(), &keys)?;
    let feed =
        Repository::local(&opts.out.join("public/index.json"), &keys.pk.to_base64())?.fetch()?;
    assert_eq!(feed.shell, baseline.shell);
    assert_eq!(feed.modules.len(), APPS.len());
    assert!(feed.modules.contains(&old));
    let files: Vec<String> = serde_json::from_reader(File::open(opts.out.join("upload.json"))?)?;
    assert_eq!(files.len(), APPS.len() * TARGETS.len());
    for file in files {
        let sig = SignatureBox::from_file(opts.out.join(format!("signatures/{file}.minisig")))?;
        minisign::verify(
            &keys.pk,
            &sig,
            File::open(opts.assets.join(file))?,
            true,
            false,
            false,
        )?;
    }
    for m in &feed.modules {
        assert_eq!(m.artifacts.len(), TARGETS.len());
        assert!(m.embed_tiers.values().all(|&tier| tier == 3));
    }
    opts.tag.push_str("-wrong");
    assert!(prepare(&opts, baseline, 200).is_err());
    Ok(())
}
