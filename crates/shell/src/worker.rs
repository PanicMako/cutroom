//! All IO and remote process lifetimes belong to background workers.
use acp_client::{Agent, Detected, Entry, Event, Manager};
use anyhow::{Context, Result, ensure};
use egui::{ColorImage, TextureHandle};
use mcp_hub::{Action, SessionRequest};
use media_brain::{Hit, Index, Library, Progress};
use planner::{Brief, EditPlan};
use project::{Project, save_json};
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
    pub plans: Vec<EditPlan>,
    pub previews: bool,
    pub report: Option<Report>,
    pub pictures: HashMap<String, TextureHandle>,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Picker {
    Files,
    Folder,
    Open,
    Style,
    Script,
}
pub enum Message {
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
    Exported(Report),
    Progress(render_farm::Event),
    Info(String),
    Error(String),
    PreviewFrame(usize, u64, TextureHandle),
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
                    Picker::Folder | Picker::Open => dialog.pick_folder().into_iter().collect(),
                    Picker::Files => dialog.pick_files().unwrap_or_default(),
                    Picker::Style => dialog
                        .add_filter("Video", &["mp4", "mov", "mkv", "webm"])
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
                let scan = !opening || !project.root.join("index.sqlite").is_file();
                let brain = daemon(&project, scan, bus, &stop)?;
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
                let brief = fs::read(project.root.join("brief.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Brief>(&bytes).ok())
                    .unwrap_or_default();
                let plans = (1..=brief.versions.min(10))
                    .filter_map(|i| planner::agent::read_plan(&project.root, &format!("v{i}")).ok())
                    .collect();
                let previews = project.root.join("renders/previews/index.json").is_file();
                let report = fs::read(project.root.join("report.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok());
                bus.send(Message::Loaded(Box::new(Loaded {
                    required: module_manager::required(&project.root),
                    project,
                    library,
                    brain,
                    brief,
                    plans,
                    previews,
                    report,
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
fn daemon(p: &Project, scan: bool, bus: &Bus, stop: &acp_client::Stop) -> Result<Brain> {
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
    if scan {
        cmd.arg("--in").arg(p.root.join("media"));
    }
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
        p.settings.agent = self.agent.clone();
        p.settings.style_cards = self.brief.style.iter().map(|s| s.id.to_string()).collect();
        p.save()?;
        save_json(&p.root.join("brief.json"), &self.brief)?;
        let library = Index::open(&p.root)?.load()?;
        if self.action == Action::Preview {
            for plan in &self.plans {
                planner::agent::write_plan(p, &library, plan)?;
            }
        }
        if self.agent == "rules" {
            match self.action {
                Action::Storyboard => {
                    for plan in planner::plan_versions(&library, &self.brief)? {
                        planner::agent::write_plan(p, &library, &plan)?;
                        p.record("rules", "write_plan", json!({"id":plan.id,"after":plan}))?;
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
                Action::All => unreachable!(),
            }
        } else {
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
                action: self.action,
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
            Action::Export => Message::Exported(serde_json::from_slice(
                &fs::read(p.root.join("report.json")).context("Retry the export.")?,
            )?),
            Action::All => unreachable!(),
        });
        Ok(())
    }
}
