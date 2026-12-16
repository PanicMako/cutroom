//! Offline integration test. Only loopback traffic, real signed indexes,
//! downloads, headless command lists and disk activation. No user data.
use crate::{bundle, root, ui};
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Intent, Session};
use minisign::KeyPair;
use module_manager::{
    Action::*, Catalog, Error, Inputs, Manager, Manifest, ModuleHome, Repository, build_version,
    package, platform,
};
use serde_json::json;
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
pub mod ui_check;
const APP: App = App::Sound;
struct Mirror {
    base: String,
    stop: mpsc::Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
    downloads: Arc<AtomicUsize>,
}
impl Mirror {
    fn start(folder: PathBuf) -> Result<Self> {
        Self::with_delay(folder, false)
    }
    fn with_delay(folder: PathBuf, delay: bool) -> Result<Self> {
        let server = tiny_http::Server::http("127.0.0.1:0").map_err(|e| anyhow::anyhow!("{e}"))?;
        let base = format!(
            "http://{}",
            server.server_addr().to_ip().context("No test port.")?
        );
        let (stop, rx) = mpsc::channel();
        let downloads = Arc::new(AtomicUsize::new(0));
        let count = downloads.clone();
        let worker = thread::spawn(move || {
            while matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                let Ok(Some(request)) = server.recv_timeout(Duration::from_millis(30)) else {
                    continue;
                };
                let name = request.url().trim_start_matches('/');
                let path = folder.join(name);
                if !name.contains(['/', ':', '\\'])
                    && let Ok(file) = File::open(path)
                {
                    if name.ends_with(".tar.zst")
                        && count.fetch_add(1, Ordering::SeqCst) == 0
                        && delay
                    {
                        let length = file
                            .metadata()
                            .ok()
                            .and_then(|m| usize::try_from(m.len()).ok());
                        let reader = ui_check::SlowFirstDownload {
                            file,
                            remaining: Some(4 * 1024 * 1024),
                        };
                        let _ = request
                            .respond(tiny_http::Response::empty(200).with_data(reader, length));
                    } else {
                        let _ = request.respond(tiny_http::Response::from_file(file));
                    }
                } else {
                    let _ = request.respond(tiny_http::Response::empty(404));
                }
            }
        });
        Ok(Self {
            base,
            stop,
            worker: Some(worker),
            downloads,
        })
    }
}
impl Drop for Mirror {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn check_agent(folder: &Path, site: &Path, base: &str) -> Result<()> {
    use acp_client::{AgentAction, discover_at, manage_agent, managed_agents};
    let agent = site.join(format!("offline-agent{}", std::env::consts::EXE_SUFFIX));
    let mock = ui::executable("mock-agent");
    ensure!(
        mock.is_file(),
        "Build the scripted agent before testing the module store."
    );
    fs::copy(mock, &agent)?;
    let source = format!("{base}/{}", agent.file_name().unwrap().to_string_lossy());
    let hash = media_brain::hash(&agent)?;
    let item: acp_client::Entry = serde_json::from_value(
        json!({"name":"Offline agent","id":"offline-agent","version":"1.0.0","distribution":{"binary":{(acp_client::platform()):{"cmd":agent.file_name().unwrap().to_string_lossy(),"archive":source,"sha256":hash}}}}),
    )?;
    let installed = item.install(folder)?;
    let id = &installed.id;
    ensure!(
        installed.command.is_file() && discover_at(&[], folder, &[]).len() == 1,
        "Agent unavailable."
    );
    manage_agent(folder, id, AgentAction::Disable)?;
    ensure!(
        installed.command.is_file()
            && discover_at(&[], folder, &[]).is_empty()
            && !managed_agents(folder)?[0].enabled,
        "Agent still enabled."
    );
    manage_agent(folder, id, AgentAction::Enable)?;
    ensure!(
        discover_at(&[], folder, &[]).len() == 1,
        "Agent not restored."
    );
    manage_agent(folder, id, AgentAction::Uninstall)?;
    ensure!(
        !installed.command.exists() && managed_agents(folder)?.is_empty() && agent.is_file(),
        "Agent uninstall affected the wrong files."
    );
    println!("Agent · local ACP registry binary installed, disabled, enabled and removed");
    Ok(())
}

pub fn probe(enabled: bool) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cli = APP.cli();
    let gui = APP.desktop();
    let session = Session::headless(APP, dir.path());
    if enabled {
        ensure!(cli.is_file() && gui.is_file(), "Missing installed binary.");
        ensure!(
            !session?.execute(Intent::Commands)?.is_null(),
            "Missing installed command catalog."
        );
    } else {
        ensure!(
            cli.as_os_str().is_empty() && gui.as_os_str().is_empty() && session.is_err(),
            "A disabled editor could launch."
        );
    }
    Ok(())
}
fn verify_launch(root: &Path, enabled: bool) -> Result<()> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("module-probe").env("CUTROOM_DATA_DIR", root);
    if enabled {
        cmd.arg("--enabled");
    }
    ensure!(
        cmd.status()?.success(),
        "An independent process did not honor module state."
    );
    Ok(())
}
/// Exercise both optional-editor fallbacks in a separate process. No changes to
/// the developer installation or global environment are needed.
pub fn defaults(out: &Path) -> Result<()> {
    let queue = render_farm::Queue::default();
    let (project, library) =
        render_farm::import(&root().join("fixtures/launch-demo"), out, "rules", &queue)?;
    let specs = mcp_hub::servers(&project.root, &ui::executable("cutroom-mcp"));
    ensure!(
        specs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>()
            == [
                "cutroom-index",
                "cutroom-project",
                "cutroom-render",
                "video",
                "motion"
            ],
        "Optional editor was advertised."
    );
    let brief = planner::Brief {
        versions: 1,
        ..Default::default()
    };
    let plans = planner::plan_versions(&library, &brief)?;
    ensure!(
        plans[0].music.is_some() && plans[0].beats.iter().any(|b| !b.sfx.is_empty()),
        "The mixer test requires both music and effects."
    );
    planner::agent::write_plan(&project, &library, &plans[0])?;
    let previews = render_farm::previews(&project, &library, &plans, &queue)?;
    let report = render_farm::export(&project, &library, &plans, previews, &queue)?;
    for output in report.pack.previews.iter().chain(&report.pack.masters) {
        crate::verify::check_movie(&project, &library, output)?;
    }
    let mut video = Session::headless(App::Video, &project.root)?;
    video.execute(Intent::Open(
        &project.root.join(&report.pack.masters[0].film),
    ))?;
    let timeline = video.execute(Intent::Timeline)?;
    for n in [2, 3] {
        ensure!(
            timeline["audio"][n]["items"]
                .as_array()
                .is_some_and(|items| !items.is_empty()),
            "Video lost the effects or music track A{}.",
            n + 1
        );
    }
    ensure!(
        module_manager::required(&project.root) == [App::Video, App::Motion],
        "A missing editor was required for a fallback output."
    );
    ensure!(report.pack.thumbnails.len() == 3, "Expected three stills.");
    for image in &report.pack.thumbnails {
        ensure!(
            image::image_dimensions(project.root.join(image))? == (1280, 720),
            "Wrong cover dimensions."
        );
    }
    println!(
        "Default editors only · Video mixed A3 effects and A4 music, exported three stills, and reopened both timelines"
    );
    Ok(())
}
fn flip(file: &Path) -> Result<()> {
    let mut data = File::options().read(true).write(true).open(file)?;
    let mut byte = [0u8; 1];
    data.read_exact(&mut byte)?;
    data.seek(SeekFrom::Start(0))?;
    data.write_all(&[byte[0] ^ 1])?;
    Ok(())
}
pub fn check() -> Result<()> {
    let evidence = ui::fresh("module-e2e")?;
    let test = tempfile::tempdir_in(&evidence)?;
    let base = test.path();
    let site = base.join("site");
    let profile = base.join("profile");
    fs::create_dir_all(&site)?;
    let mirror = Mirror::start(site.clone())?;
    let keys = KeyPair::generate_unencrypted_keypair()?;
    let url = format!("{}/index.json", mirror.base);
    let repo = Repository::new(&url, &keys.pk.to_base64())?;
    let home = ModuleHome::isolated(&profile);
    let manager = Manager::new(home.clone(), Some(repo.clone()));
    let project = project::Project::create(
        profile.join("Library/Keep.cutroom"),
        project::Settings::default(),
    )?;
    let marker = project.root.join("media/original.wav");
    fs::write(&marker, b"keep this original")?;
    let setting = profile.join("settings.json");
    fs::write(&setting, b"{}")?;
    let src = root().join("third_party/bin");
    if !src.join(APP.executable(false)).is_file() {
        ensure!(
            Command::new("just")
                .args(["desktop", APP.id()])
                .status()?
                .success(),
            "The Sound desktop build failed."
        );
    }
    let mut manifests = Vec::new();
    for rev in 1..=3 {
        manifests.push(bundle::manifest(APP, rev, &site, &src, None)?);
    }
    let mut bad = Manifest::pinned(APP, 4);
    let bogus = site.join("broken");
    fs::write(&bogus, b"not an executable")?;
    let artifact = package(
        &bad,
        Inputs {
            cli: &bogus,
            desktop: &src.join(APP.executable(false)),
            upstream: &root().join("third_party").join(APP.slug()),
        },
        &site.join("bad.tar.zst"),
        "bad.tar.zst".into(),
    )?;
    bad.artifacts.insert(platform(), artifact);
    manifests.push(bad);
    let mut incompatible = Manifest::pinned(APP, 5);
    incompatible.artifacts = manifests[0].artifacts.clone();
    incompatible.shell_api = ">=99".parse()?;
    let mut foreign = Manifest::pinned(APP, 6);
    foreign.artifacts.insert(
        module_manager::TARGETS
            .iter()
            .find(|&&t| t != platform())
            .unwrap()
            .to_string(),
        manifests[0].artifacts[&platform()].clone(),
    );
    let publish = |n: usize, revision: u64| -> Result<()> {
        let mut list = manifests[..n].to_vec();
        list.extend([incompatible.clone(), foreign.clone()]);
        bundle::write_catalog(
            &site,
            &Catalog {
                schema: 1,
                revision,
                modules: list,
                shell: None,
            },
            &keys,
        )
    };
    publish(1, 1)?;
    let version = |rev| build_version(APP, rev);
    let current = |rev| -> Result<()> {
        let status = manager.status(APP)?;
        ensure!(
            status.version == Some(version(rev))
                && status.enabled
                && home.current(APP)? == Some(version(rev).to_string()),
            "Wrong activated version for r{rev}."
        );
        let dir = home.folder(APP).join(version(rev).to_string());
        for name in [
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "NOTICE",
            "ATTRIBUTION.md",
            "module.toml",
            "icons/sound.svg",
        ] {
            ensure!(dir.join(name).metadata()?.len() > 0, "Missing {name}.");
        }
        #[cfg(unix)]
        ensure!(
            home.folder(APP).join("current").is_symlink(),
            "Missing current symlink."
        );
        Ok(())
    };
    let wrong = KeyPair::generate_unencrypted_keypair()?;
    ensure!(
        matches!(
            Repository::new(&url, &wrong.pk.to_base64())?.fetch(),
            Err(Error::Signature)
        ),
        "Wrong publisher accepted."
    );
    flip(&site.join("index.json"))?;
    ensure!(
        manager.apply(APP, Install) == Err(Error::Signature),
        "Altered catalog was accepted."
    );
    flip(&site.join("index.json"))?;
    let incompatible = manager.apply(APP, InstallVersion(version(5))).unwrap_err();
    ensure!(
        incompatible == Error::Incompatible && incompatible.to_string().contains("Update"),
        "Unhelpful compatibility message."
    );
    ensure!(
        manager.apply(APP, InstallVersion(version(6))) == Err(Error::Target),
        "Wrong architecture accepted."
    );
    ensure!(
        mirror.downloads.load(Ordering::SeqCst) == 0,
        "Downloaded before checking compatibility."
    );
    println!(
        "Rejected wrong signer, modified index, incompatible shell API and foreign target before downloading"
    );
    let archive = site.join(&manifests[0].artifacts[&platform()].url);
    flip(&archive)?;
    ensure!(
        manager.apply(APP, Install) == Err(Error::Integrity) && home.current(APP)?.is_none(),
        "Corrupted download activated."
    );
    flip(&archive)?;
    println!("Rejected a byte-altered archive using SHA-256");
    let offers = manager.check_updates()?;
    let download = &manifests[0].artifacts[&platform()];
    ensure!(
        offers.editors.is_empty()
            && offers.offers
                == [module_manager::Offer {
                    app: APP,
                    version: version(1),
                    bytes: download.size
                }],
        "The catalog did not advertise the compatible uninstalled editor and its download size."
    );
    let mut partial = Vec::new();
    let stopped = manager.apply_with_progress(APP, Install, |n, total| {
        partial.push((n, total));
        n < total / 5
    });
    ensure!(
        stopped == Err(Error::Cancelled)
            && partial.first() == Some(&(0, download.size))
            && partial
                .last()
                .is_some_and(|(n, total)| *n > 0 && *n < *total)
            && !home.metadata(APP).exists()
            && fs::read_dir(home.folder(APP))?.next().is_none(),
        "Stopping the download left an installation or temporary files behind."
    );
    let mut progress = Vec::new();
    let installed = manager.apply_with_progress(APP, Install, |n, total| {
        progress.push((n, total));
        true
    })?;
    ensure!(
        progress.len() > 3
            && progress.first() == Some(&(0, download.size))
            && progress.last() == Some(&(download.size, download.size))
            && progress
                .windows(2)
                .all(|pair| pair[0].0 <= pair[1].0 && pair[0].1 == pair[1].1)
            && installed.installed_bytes > 0
            && installed.managed_bytes > installed.installed_bytes
            && !installed.repair,
        "Installation size or transfer progress was inaccurate."
    );
    println!(
        "Verified {} byte reports, stopped before activation, retried and installed {} bytes.",
        progress.len(),
        installed.installed_bytes
    );
    current(1)?;
    verify_launch(&profile, true)?;
    let lease = home.lease(APP)?;
    for action in [Update, Disable, Uninstall, Enable, Reinstall, Rollback] {
        ensure!(
            manager.apply(APP, action) == Err(Error::InUse),
            "Active editor was modified."
        );
    }
    drop(lease);
    let cli = home.resolve(APP, true).unwrap();
    manager.apply(APP, Disable)?;
    ensure!(
        cli.is_file() && !manager.status(APP)?.enabled && home.lease(APP).is_err(),
        "Disable failed."
    );
    verify_launch(&profile, false)?;
    manager.apply(APP, Enable)?;
    current(1)?;
    verify_launch(&profile, true)?;
    println!(
        "Installed r1, blocked changes while leased, disabled both launch paths and enabled r1"
    );
    publish(2, 2)?;
    let offers = manager.check_updates()?;
    ensure!(
        offers.revision == 2
            && !offers.offline
            && offers.installers.is_empty()
            && offers.editors
                == [module_manager::EditorUpdate {
                    app: APP,
                    installed: version(1),
                    offered: version(2),
                }]
            && manager.status(APP)?.version == Some(version(1)),
        "The read-only update check selected an incompatible target or changed the installation."
    );
    let before = fs::read(home.metadata(APP))?;
    ensure!(
        manager.apply_with_progress(APP, Update, |n, total| n < total) == Err(Error::Cancelled)
            && before == fs::read(home.metadata(APP))?
            && !home.folder(APP).join(version(2).to_string()).exists(),
        "Stopping on the final chunk changed the installed version."
    );
    current(1)?;
    manager.apply(APP, Update)?;
    current(2)?;
    ensure!(
        manager.check_updates()?.editors.is_empty(),
        "An installed update was offered twice."
    );
    manager.apply(APP, Rollback)?;
    current(1)?;
    let active = home
        .folder(APP)
        .join(version(1).to_string())
        .join("module.toml");
    let mut legacy = manifests[0].metadata();
    for tier in legacy.embed_tiers.values_mut() {
        *tier = 1;
    }
    fs::write(&active, toml::to_string_pretty(&legacy)?)?;
    let old = manager.status(APP)?;
    ensure!(
        old.repair
            && !old.enabled
            && !old.actions().contains(&Enable)
            && manager.apply(APP, Enable) == Err(Error::Repair),
        "A legacy floating editor was marked runnable."
    );
    manager.apply(APP, Reinstall)?;
    current(1)?;
    println!(
        "A legacy floating editor was blocked, repaired from a verified package and re-enabled."
    );
    manager.apply(APP, Uninstall)?;
    ensure!(
        !home.folder(APP).exists() && !manager.status(APP)?.enabled,
        "Uninstall left a runnable module."
    );
    verify_launch(&profile, false)?;
    manager.apply(APP, Reinstall)?;
    current(1)?;
    manager.apply(APP, Update)?;
    current(2)?;
    publish(3, 3)?;
    manager.apply(APP, Update)?;
    current(3)?;
    ensure!(
        !home.folder(APP).join(version(1).to_string()).exists()
            && manager.status(APP)?.previous == Some(version(2)),
        "Did not retain only two versions."
    );
    ensure!(
        manager.apply(APP, Update) == Err(Error::UpToDate),
        "Replaced an identical version."
    );
    println!(
        "Updated, rolled back, uninstalled and reinstalled the last-used version. Only r2 and r3 retained"
    );
    publish(4, 4)?;
    ensure!(
        manager.apply(APP, Update) == Err(Error::Health),
        "Broken candidate did not fail health."
    );
    current(3)?;
    verify_launch(&profile, true)?;
    ensure!(
        !home.folder(APP).join(version(4).to_string()).exists(),
        "Rejected build was retained."
    );
    publish(3, 3)?;
    ensure!(
        manager.apply(APP, Update) == Err(Error::Stale),
        "Signed replay was accepted."
    );
    current(3)?;
    manager.apply(APP, Rollback)?;
    current(2)?;
    ensure!(
        fs::read(marker)? == b"keep this original" && fs::read(setting)? == b"{}",
        "User files were changed."
    );
    println!(
        "Signed r4 failed command health and automatically restored r3. Replay rejected. Manual rollback to r2 passed"
    );
    publish(1, 5)?;
    let requests = mirror.downloads.load(Ordering::SeqCst);
    ensure!(
        manager.apply(APP, Reinstall) == Err(Error::OlderRelease)
            && requests == mirror.downloads.load(Ordering::SeqCst),
        "Reinstall silently downgraded an editor when the exact build went missing."
    );
    current(2)?;
    println!("A fresh index offering only r1 could not silently downgrade r2 during reinstall");
    let offline = Manager::new(ModuleHome::with_bundle(base.join("packaged"), &src), None);
    let original = offline.status(APP)?;
    ensure!(
        original.bundled && original.enabled,
        "Missing included Sound."
    );
    offline.apply(APP, Uninstall)?;
    ensure!(
        !offline.status(APP)?.enabled && offline.home.resolve(APP, true).is_none(),
        "Uninstalled Sound was still usable."
    );
    let removed = offline.status(APP)?;
    ensure!(
        removed.version.is_none()
            && !removed.bundled
            && removed.included_version == original.version
            && removed.last_used == original.version,
        "The editor list lost the version available for an offline restore."
    );
    let restored = offline.apply(APP, Reinstall)?;
    ensure!(
        restored.bundled
            && restored.enabled
            && restored.version == original.version
            && !offline.home.folder(APP).exists(),
        "Reinstall did not restore the shipped editor in place."
    );
    println!(
        "Offline reinstall · restored the bundled editor without a network or a duplicate copy"
    );
    check_agent(&profile.join("agents"), &site, &mirror.base)?;
    let defaults = base.join("defaults");
    ui::default_bundle(&defaults, false)?;
    let mut test = Command::new(std::env::current_exe()?);
    test.env("CUTROOM_MODULE_DIR", &defaults)
        .env("CUTROOM_DATA_DIR", base.join("new-user"))
        .env_remove("CUTROOM_CLI_DIR")
        .args(["module-probe", "--defaults"])
        .arg(&evidence);
    ui::run(&mut test, 180)?;
    let result = json!({"target":platform(),"module":APP.id(),"revision":5,"artifact_requests":mirror.downloads.load(Ordering::SeqCst),
        "active":manager.status(APP)?.version,"actions":["install","disable","enable","update","rollback","uninstall","reinstall"],
        "rejections":["wrong key","catalog tampering","incompatible shell","architecture","corrupt archive","running module","failed health","replay","silent downgrade"],"agent_lifecycle":true,"kept_projects":true,"default_editors":["video","motion"],"offline_restore":true});
    project::save_json(&evidence.join("report.json"), &result)?;
    println!("Module checks passed in {}", evidence.display());
    Ok(())
}
