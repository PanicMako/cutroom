//! All IO and remote process lifetimes belong to background workers.
use acp_client::{Agent, Detected, Entry, Event, Manager};
use anyhow::{Context, Result, ensure};
use egui::{ColorImage, TextureHandle};
use mcp_hub::{Action, SessionRequest};
use media_brain::{Hit, Index, Library, Progress};
use planner::{Brief, EditPlan};
use project::Project;
use render_farm::{Queue, Report};
use serde_json::json;
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Sender},
    thread,
    time::{Duration, Instant},
};
use style_lib::StyleCard;
pub struct Brain {
    child: Option<Child>,
    pub address: String,
    _socket: tempfile::TempDir,
}
impl Drop for Brain {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}
pub struct Loaded {
    pub project: Project,
    pub required: Vec<craft_adapter::App>,
    pub library: Library,
    pub brain: Brain,
    pub brief: Brief,
    pub review: crate::review::Update,
    pub local: crate::creative::LocalLibrary,
    pub pictures: HashMap<String, TextureHandle>,
    pub covers: Vec<TextureHandle>,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Picker {
    Voice,
    StyleFolder,
    Logo,
    Lut,
    Analytics,
    Files,
    Folder,
    Open,
    Style,
    Script,
}
pub enum Message {
    Levels(String),
    Published,
    Edition(PathBuf),
    #[cfg(feature = "translations")]
    Translated(Vec<String>),
    Saved(planner::Collection),
    Logo(Library, String, TextureHandle),
    Lut(String),
    DropOffs(Vec<style_lib::DropOff>),
    Hook(crate::creative::HookPreview),
    Taste(Box<style_lib::Taste>),
    Reviewed(Box<crate::review::Update>),
    CommentSaved(u64),
    Revisions(crate::review::Review),
    Inventory(crate::modules::Inventory),
    Picked(Picker, Vec<PathBuf>),
    Agents(Vec<Detected>),
    Catalog(Vec<Entry>),
    Installed(Agent),
    Loaded(Box<Loaded>),
    Indexing(Progress),
    Search(String, Vec<Hit>),
    Style(Box<StyleCard>),
    Agent(Event),
    Approve(String, Sender<bool>),
    Storyboards(Vec<EditPlan>),
    Documents(Vec<craft_adapter::App>),
    Previews,
    Covers(Vec<TextureHandle>),
    Exported(Report),
    Progress(render_farm::Event),
    Info(String),
    Error(String),
    UpdatedLibrary(Library),
}
#[derive(Clone)]
pub struct Bus {
    pub ctx: egui::Context,
    pub tx: Sender<Message>,
}
impl Bus {
    pub fn send(&self, event: Message) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }
    pub fn do_work(
        &self,
        what: &'static str,
        job: impl FnOnce(&Bus) -> Result<()> + Send + 'static,
    ) {
        let bus = self.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(error) = job(&bus) {
                if cfg!(debug_assertions) && std::env::var_os("CUTROOM_DIAGNOSTICS").is_some() {
                    eprintln!("{what} {error:#}");
                }
                bus.send(Message::Error(what.into()));
            }
        });
    }
    pub fn pick(&self, mode: Picker) {
        self.do_work(
            "The file picker could not open. Drop a local folder here.",
            move |bus| {
                let dialog = rfd::FileDialog::new();
                let chosen = match mode {
                    Picker::Voice => dialog
                        .add_filter(
                            "Own recording",
                            &["wav", "m4a", "flac", "mp3", "aiff", "ogg", "aac"],
                        )
                        .pick_file()
                        .into_iter()
                        .collect(),
                    Picker::Folder | Picker::Open | Picker::StyleFolder => {
                        dialog.pick_folder().into_iter().collect()
                    }
                    Picker::Files => dialog.pick_files().unwrap_or_default(),
                    Picker::Style => dialog
                        .add_filter("Video", &["mp4", "mov", "mkv", "webm"])
                        .pick_files()
                        .unwrap_or_default(),
                    Picker::Lut => dialog
                        .add_filter("3D color lookup table", &["cube"])
                        .pick_file()
                        .into_iter()
                        .collect(),
                    Picker::Logo => dialog
                        .add_filter("Logo", &["png", "jpg", "jpeg"])
                        .pick_file()
                        .into_iter()
                        .collect(),
                    Picker::Analytics => dialog
                        .add_filter("Retention CSV", &["csv"])
                        .pick_file()
                        .into_iter()
                        .collect(),
                    Picker::Script => dialog
                        .add_filter("Script", &["md", "txt"])
                        .pick_file()
                        .into_iter()
                        .collect(),
                };
                bus.send(Message::Picked(mode, chosen));
                Ok(())
            },
        );
    }
    pub fn covers(&self, p: &Project, report: &Report) -> Vec<TextureHandle> {
        report
            .pack
            .thumbnails
            .iter()
            .filter_map(|path| self.texture(&p.scoped(path).ok()?, 540).ok())
            .collect()
    }
    pub fn texture(&self, path: &Path, width: u32) -> Result<TextureHandle> {
        let image = image::open(path)?.thumbnail(width, width).to_rgba8();
        let data = ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_raw(),
        );
        Ok(self
            .ctx
            .load_texture("footage", data, egui::TextureOptions::LINEAR))
    }
    pub fn import(&self, paths: Vec<PathBuf>, out: PathBuf, agent: String, stop: acp_client::Stop) {
        self.do_work(
            "Indexing stopped. Check the footage, FFmpeg and free disk space, then retry.",
            move |bus| {
                ensure!(!paths.is_empty(), "Choose media first.");
                let opening = paths.len() == 1 && paths[0].join("project.toml").is_file();
                let project = if opening {
                    Project::open(&paths[0])?
                } else if paths.len() == 1 && paths[0].is_dir() {
                    render_farm::stage(&paths[0], &out, &agent, &Queue::default())?
                } else {
                    selected_files(&paths, &out, &agent)?
                };
                // Checking source digests on reopen also catches an edited
                // script, replaced media and moved project folders. The
                // daemon reuses cached analysis for unchanged sources.
                let brain = daemon(&project, bus, &stop)?;
                let library = Index::open(&project.root)?.load()?;
                let mut pictures = HashMap::new();
                for m in &library.media {
                    let Some(key) = m.frames.first() else {
                        continue;
                    };
                    if let Ok(img) = bus.texture(&key.path, 400) {
                        pictures.insert(m.id.clone(), img);
                    }
                }
                let mut brief = Brief::load(&project)?;
                if !opening {
                    brief.full_pack = true;
                }
                let review = crate::review::Update::load(&project, brief.versions)?;
                let local = crate::creative::LocalLibrary::open(&library)?;
                bus.send(Message::Loaded(Box::new(Loaded {
                    covers: review
                        .report
                        .as_ref()
                        .map(|r| bus.covers(&project, r))
                        .unwrap_or_default(),
                    required: module_manager::required(&project.root),
                    project,
                    library,
                    brain,
                    brief,
                    review,
                    local,
                    pictures,
                })));
                Ok(())
            },
        )
    }
    pub fn search(&self, address: String, q: String) {
        self.do_work(
            "Search lost the index. Reopen this project and try again.",
            move |bus| {
                let hits = media_brain::service::remote(&address, "search", json!({"query":q}))?;
                bus.send(Message::Search(q, serde_json::from_value(hits)?));
                Ok(())
            },
        );
    }
    pub fn run(&self, task: EditTask) {
        self.do_work(
            "The edit stopped. Check your agent login and installed modules, then retry this step.",
            move |bus| task.run(bus),
        );
    }
}
fn selected_files(paths: &[PathBuf], out: &Path, agent: &str) -> Result<Project> {
    let tmp = tempfile::tempdir()?;
    let base = tmp.path().join("New edit");
    fs::create_dir(&base)?;
    let mut sources = vec![];
    for path in paths {
        if path.is_dir() {
            sources.extend(media_brain::sources(path)?);
        } else if media_brain::kind(path).is_some() {
            sources.push(path.clone());
        } else if path.extension().is_some_and(|s| s == "md" || s == "txt") {
            fs::copy(path, base.join("script.md"))?;
        }
    }
    for (i, path) in sources.iter().enumerate() {
        if path.components().any(|c| {
            matches!(
                c.as_os_str()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .as_str(),
                "style-ref" | "style-refs" | "style-references"
            )
        }) {
            continue;
        }
        let dest = base.join(format!(
            "{i:03}-{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        if fs::hard_link(path, &dest).is_err() {
            fs::copy(path, &dest)?;
        }
        for ext in ["srt", "vtt"] {
            if path.with_extension(ext).is_file() {
                fs::copy(path.with_extension(ext), dest.with_extension(ext))?;
            }
        }
    }
    render_farm::stage(&base, out, agent, &Queue::default())
}
fn daemon(p: &Project, bus: &Bus, stop: &acp_client::Stop) -> Result<Brain> {
    let socket = tempfile::tempdir()?;
    let address = if cfg!(target_os = "macos") {
        socket.path().join("brain").to_string_lossy().into_owned()
    } else {
        format!("brain-{}", uuid::Uuid::new_v4())
    };
    let mut cmd = Command::new(mcp_hub::sibling("cutroom-brain")?);
    cmd.arg("--project")
        .arg(&p.root)
        .arg("--socket")
        .arg(&address)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    cmd.arg("--in").arg(p.scoped(Path::new("media"))?);
    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take().unwrap();
    let mut brain = Brain {
        child: Some(child),
        address,
        _socket: socket,
    };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(progress) = serde_json::from_str::<Progress>(&line)
                && tx.send(progress).is_err()
            {
                break;
            }
        }
    });
    loop {
        ensure!(
            !stop.cancelled() && brain.child.as_mut().unwrap().try_wait()?.is_none(),
            "Indexing stopped."
        );
        while let Ok(p) = rx.try_recv() {
            bus.send(Message::Indexing(p));
        }
        if media_brain::service::remote(&brain.address, "summary", json!({})).is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(18));
    }
    Ok(brain)
}
pub struct EditTask {
    pub editors: Vec<craft_adapter::Endpoint>,
    pub project: Project,
    pub brief: Brief,
    pub plans: Vec<EditPlan>,
    pub agent: String,
    pub action: Action,
    pub manager: Manager,
    pub queue: Queue,
}
impl EditTask {
    fn run(mut self, bus: &Bus) -> Result<()> {
        let p = &mut self.project;
        if self.action == Action::Storyboard {
            let lib = Index::open(&p.root)?.load()?;
            crate::creative::attach_assets(p, &lib, self.brief.look(), bus)?;
            planner::Inputs::invalidate(p)?;
        } else {
            ensure!(
                planner::Inputs::current(p, &Index::open(&p.root)?.load()?)?,
                "The source or brief changed. Plan the storyboards again."
            );
        }
        p.settings.agent = self.agent.clone();
        p.settings.brand_kit = Some(self.brief.look().name.clone());
        p.settings.style_cards = self.brief.style.iter().map(|s| s.id.to_string()).collect();
        p.save()?;
        self.brief.save(p)?;
        let library = Index::open(&p.root)?.load()?;
        let inputs = planner::Inputs::capture(p, &library)?;
        if self.action == Action::Preview {
            for plan in &self.plans {
                if planner::agent::read_plan(&p.root, &plan.id).as_ref().ok() != Some(plan) {
                    planner::review::save_plan(
                        p,
                        &library,
                        plan,
                        "user",
                        "Edited the storyboard before preview",
                    )?;
                }
            }
        }
        if self.agent == "rules" {
            match self.action {
                Action::Storyboard => {
                    for plan in planner::plan_versions(&library, &self.brief)? {
                        planner::review::save_plan(
                            p,
                            &library,
                            &plan,
                            "rules",
                            "Planned the storyboard",
                        )?;
                    }
                }
                Action::Preview => {
                    render_farm::previews(p, &library, &self.plans, &self.queue)?;
                }
                Action::Export => {
                    let previews = serde_json::from_slice(&fs::read(
                        p.root.join("renders/previews/index.json"),
                    )?)?;
                    render_farm::export(p, &library, &self.plans, previews, &self.queue)?;
                }
                Action::Comment(_) | Action::All => unreachable!(),
            }
        } else {
            self.run_agent(bus, self.action)?;
        }
        let p = &self.project;
        if self.action == Action::Storyboard {
            for n in 1..=self.brief.versions {
                planner::agent::read_plan(&p.root, &format!("v{n}"))?.validate(&library)?;
            }
            inputs.save(p)?;
        }
        if matches!(self.action, Action::Storyboard | Action::Preview) {
            bus.send(Message::Revisions(
                crate::review::Update::load(p, self.brief.versions)?.review,
            ));
        }
        if matches!(self.action, Action::Preview | Action::Export) {
            bus.send(Message::Documents(module_manager::required(&p.root)));
        }
        bus.send(match self.action {
            Action::Storyboard => Message::Storyboards(
                (1..=self.brief.versions)
                    .map(|i| planner::agent::read_plan(&p.root, &format!("v{i}")))
                    .collect::<Result<Vec<_>>>()?,
            ),
            Action::Preview => Message::Previews,
            Action::Export => {
                let report = serde_json::from_slice(
                    &fs::read(p.root.join("report.json")).context("Retry the export.")?,
                )?;
                bus.send(Message::Covers(bus.covers(p, &report)));
                Message::Exported(report)
            }
            Action::Comment(_) | Action::All => unreachable!(),
        });
        Ok(())
    }
    pub fn run_agent(&self, bus: &Bus, action: Action) -> Result<()> {
        let p = &self.project;
        let agent = if self.agent == "mock" {
            Agent::new(
                "mock",
                "Scripted agent",
                mcp_hub::sibling("mock-agent")?,
                vec![],
            )
        } else {
            acp_client::resolve(&self.agent)?
        };
        let request = SessionRequest {
            project: p,
            agent: &agent,
            binary: &mcp_hub::sibling("cutroom-mcp")?,
            action,
        };
        mcp_hub::run_with_editors(
            &self.manager,
            request,
            &self.editors,
            Some(self.queue.clone()),
            |event| {
                if let Event::Permission { title, .. } = &event {
                    let (tx, rx) = mpsc::channel();
                    bus.send(Message::Approve(title.clone(), tx));
                    let start = Instant::now();
                    while !self.manager.stop.cancelled()
                        && start.elapsed() < Duration::from_secs(300)
                    {
                        match rx.recv_timeout(Duration::from_millis(100)) {
                            Ok(decision) => return decision,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
                            Err(_) => {}
                        }
                    }
                } else {
                    bus.send(Message::Agent(event));
                }
                false
            },
        )?;
        Ok(())
    }
}
