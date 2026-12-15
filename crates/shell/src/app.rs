use crate::{
    Options,
    player::Player,
    smoke::Smoke,
    worker::{Brain, Bus, EditTask, Message, Picker},
};
use acp_client::{Detected, Entry, Event, Manager};
use egui::{Context, Key, TextureHandle, Ui};
use mcp_hub::Action;
use media_brain::{Bin, Hit, Library};
use planner::{Brief, EditPlan};
use project::Project;
use render_farm::{Queue, Report};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};
use ui_kit::{PERSONAS, Palette};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    Index,
    Plan,
    Render,
    Export,
    Install,
    Style,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    Agents,
    Store,
    Needs,
    About,
}
pub struct Studio {
    pub editors: crate::editors::Editors,
    pub store: crate::modules::Store,
    pub t: Palette,
    pub pro: bool,
    pub side: bool,
    pub persona: usize,
    pub step: usize,
    pub dialog: Option<Dialog>,
    pub live: bool,
    pub available: Vec<usize>,
    pub project: Option<Project>,
    pub lib: Library,
    pub brain: Option<Brain>,
    pub output: PathBuf,
    pub pictures: HashMap<String, TextureHandle>,
    pub plans: Vec<EditPlan>,
    pub brief: Brief,
    pub selected: usize,
    pub approved: bool,
    pub report: Option<Report>,
    pub busy: Option<Busy>,
    pub progress: (String, f32),
    pub error: Option<String>,
    pub status: String,
    pub notes: Vec<String>,
    pub bus: Bus,
    rx: Receiver<Message>,
    pub manager: Manager,
    pub queue: Queue,
    pub paused: bool,
    pub approval: Option<(String, Sender<bool>)>,
    pub agents: Vec<Detected>,
    pub catalog: Vec<Entry>,
    pub agent: String,
    pub agent_query: String,
    pub query: String,
    pub matches: Vec<Hit>,
    pub filter: Option<Bin>,
    pub clean: bool,
    pub tone: usize,
    pub platform: usize,
    pub goal: usize,
    pub audience: usize,
    pub template: usize,
    pub style: usize,
    pub cards: Vec<style_lib::StyleCard>,
    pub player: Player,
    pub comment: String,
    pub smoke: Option<Smoke>,
    pub started: Instant,
    pub first_frame: Option<f64>,
}
impl Studio {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Options, start: Instant) -> Self {
        let ctx = &cc.egui_ctx;
        ui_kit::fonts(ctx);
        let t = Palette::new(args.light);
        t.apply(ctx);
        let (tx, rx) = mpsc::channel();
        let bus = Bus {
            ctx: ctx.clone(),
            tx,
        };
        let output = args.output.unwrap_or_else(|| {
            directories::UserDirs::new()
                .and_then(|d| {
                    d.video_dir()
                        .map(Path::to_owned)
                        .or_else(|| d.document_dir().map(Path::to_owned))
                })
                .unwrap_or_else(std::env::temp_dir)
                .join(&project::BRAND.name)
        });
        let checking = args.embed_check.is_some();
        let smoke = args
            .embed_check
            .map(Smoke::embed)
            .or_else(|| {
                args.default_check
                    .map(|dir| Smoke::defaults(dir, args.path.is_some()))
            })
            .or_else(|| args.smoke.map(Smoke::new));
        let agent = if smoke.is_some() { "mock" } else { "rules" }.into();
        let mut studio = Self {
            editors: crate::editors::Editors::new(checking),
            t,
            pro: args.pro,
            side: true,
            persona: 0,
            step: 0,
            dialog: None,
            live: false,
            available: vec![0],
            store: Default::default(),
            project: None,
            lib: Library::default(),
            brain: None,
            output,
            pictures: HashMap::new(),
            plans: vec![],
            brief: Brief::default(),
            selected: 0,
            approved: false,
            report: None,
            busy: None,
            progress: (String::new(), 0.),
            error: None,
            status: String::new(),
            notes: vec![],
            bus,
            rx,
            manager: Manager::default(),
            queue: Queue::default(),
            paused: false,
            approval: None,
            agents: vec![],
            catalog: vec![],
            agent,
            agent_query: String::new(),
            query: String::new(),
            matches: vec![],
            filter: None,
            clean: false,
            tone: 0,
            platform: 0,
            goal: 0,
            audience: 0,
            template: 0,
            style: 0,
            cards: style_lib::starters().into_iter().collect(),
            player: Player::default(),
            comment: String::new(),
            smoke,
            started: start,
            first_frame: None,
        };
        studio.bus.do_work(
            "The module list could not load. Check your application data folder.",
            |bus| bus.inventory(None, None),
        );
        studio.bus.do_work(
            "Agent discovery is unavailable. Use the local editor or refresh the agent list.",
            |bus| {
                bus.send(Message::Agents(acp_client::discover()?));
                Ok(())
            },
        );
        if let Some(path) = args.path {
            studio.import(vec![path]);
        }
        studio
    }
    pub fn agent_name(&self) -> &str {
        match self.agent.as_str() {
            "mock" => "Scripted agent",
            "rules" => "Local editor",
            id => self
                .agents
                .iter()
                .find(|a| a.id == id)
                .and_then(|a| a.adapter.as_ref())
                .map_or(id, |a| &a.name),
        }
    }
    pub fn note(&mut self, text: impl Into<String>) {
        if self.notes.len() >= 60 {
            self.notes.remove(0);
        }
        let text = text.into();
        if self.notes.last() != Some(&text) {
            self.notes.push(text);
        }
    }
    fn start(&mut self, job: Busy, text: &str) {
        self.error = None;
        self.status.clear();
        self.busy = Some(job);
        self.paused = false;
        self.progress = (text.into(), 0.);
        self.manager = Manager::default();
        let bus = self.bus.clone();
        self.queue = Queue::new(move |event| bus.send(Message::Progress(event)));
        self.note(text);
    }
    pub fn import(&mut self, paths: Vec<PathBuf>) {
        if self.busy.is_some() || paths.is_empty() {
            return;
        }
        self.persona = 0;
        self.step = 0;
        self.notes.clear();
        self.start(Busy::Index, "Organizing footage");
        self.bus.import(
            paths,
            self.output.clone(),
            self.agent.clone(),
            self.manager.stop.clone(),
        );
    }
    pub fn submit(&mut self, action: Action) {
        if self.busy.is_some() {
            return;
        }
        let Some(mut p) = self.project.clone() else {
            return;
        };
        if matches!(action, Action::Preview | Action::Export) {
            let mut needs = vec![craft_adapter::App::Video];
            if self
                .plans
                .iter()
                .any(|p| p.beats.iter().any(|b| !b.motion_graphics.is_empty()))
            {
                needs.push(craft_adapter::App::Motion);
            }
            if !self.require(&needs) {
                return;
            }
        }
        match action {
            Action::Storyboard => {
                self.start(Busy::Plan, "Planning the storyboards");
                p.settings.brief = self.brief_summary();
                self.brief.style = self.cards.get(self.style).cloned();
            }
            Action::Preview => self.start(Busy::Render, "Rendering the approved stories"),
            Action::Export => self.start(Busy::Export, "Exporting the finished cuts"),
            Action::All => return,
        }
        let task = EditTask {
            editors: self
                .editors
                .tabs
                .values()
                .filter(|e| e.launch.root == p.root && e.launch.document.is_some())
                .filter_map(|e| e.status().endpoint)
                .collect(),
            project: p,
            brief: self.brief.clone(),
            plans: self.plans.clone(),
            agent: self.agent.clone(),
            action,
            manager: self.manager.clone(),
            queue: self.queue.clone(),
        };
        if self.live && action == Action::Preview && !self.approved && self.available.contains(&1) {
            self.switch(1);
            self.editors.pending = Some(task);
            self.note("Opening the selected storyboard in Video.");
        } else {
            self.bus.run(task);
        }
    }
    pub fn pause(&mut self) {
        self.paused = !self.paused;
        self.manager.stop.pause(self.paused);
        self.queue.control.pause(self.paused);
    }
    pub fn stop(&mut self) {
        self.manager.stop.cancel();
        self.queue.control.cancel();
        self.approval = None;
        self.paused = false;
    }
    pub fn switch(&mut self, persona: usize) {
        if !self.available.contains(&persona) {
            self.require(&[craft_adapter::APPS[persona - 1]]);
            return;
        }
        if persona > 0 {
            self.pro = true;
        }
        self.persona = persona;
        self.dialog = None;
        self.bus
            .ctx
            .send_viewport_cmd(egui::ViewportCommand::Title(crate::title(
                PERSONAS[persona],
            )));
    }
    pub fn can_step(&self, n: usize) -> bool {
        match n {
            0 => true,
            1 => self.project.is_some(),
            2 => !self.plans.is_empty(),
            3 | 4 => self.approved,
            _ => false,
        }
    }
    pub fn reveal(&self, path: PathBuf) {
        self.bus.do_work(
            "The folder could not open. Check its location and try again.",
            move |_| {
                let cmd = if cfg!(target_os = "macos") {
                    "open"
                } else if cfg!(windows) {
                    "explorer.exe"
                } else {
                    "xdg-open"
                };
                std::process::Command::new(cmd).arg(&path).status()?;
                Ok(())
            },
        );
    }
    pub fn pick(&mut self, picker: Picker, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        match picker {
            Picker::Style => {
                self.start(Busy::Style, "Measuring the reference rhythm");
                self.bus.do_work(
                    "The style could not be measured. Choose a playable local video.",
                    move |bus| {
                        let card = style_lib::analyze(&paths[0], "My reference")?;
                        bus.send(Message::Style(Box::new(card)));
                        Ok(())
                    },
                );
            }
            Picker::Script => {
                let Some(project) = self.project.clone() else {
                    return;
                };
                self.bus.do_work(
                    "Check that your script is a readable text file.",
                    move |bus| {
                        let script = fs::read_to_string(&paths[0])?;
                        let mut index = media_brain::Index::open(&project.root)?;
                        let mut library = index.load()?;
                        library.set_script(&script);
                        index.store(&library, false)?;
                        project::atomic_write(
                            &project.root.join("media/script.md"),
                            script.as_bytes(),
                        )?;
                        bus.send(Message::UpdatedLibrary(library));
                        Ok(())
                    },
                );
            }
            _ => self.import(paths),
        }
    }
    fn receive(&mut self, msg: Message) {
        match msg {
            Message::Inventory(inv) => self.store_loaded(inv),
            Message::Documents(required) => self.store.required = required,
            Message::Agents(agents) => self.agents = agents,
            Message::Catalog(entries) => self.catalog = entries,
            Message::Installed(agent) => {
                self.agent = agent.id;
                self.busy = None;
                self.dialog = None;
                self.bus.do_work("Refresh the local agent list.", |bus| {
                    bus.inventory(None, None)?;
                    bus.send(Message::Agents(acp_client::discover()?));
                    Ok(())
                });
            }
            Message::Picked(mode, paths) => self.pick(mode, paths),
            Message::Loaded(loaded) => {
                self.busy = None;
                self.step = 0;
                self.editors.tabs.clear();
                self.store.required = loaded.required;
                self.project = Some(loaded.project);
                self.check_requirements();
                self.lib = loaded.library;
                self.brain = Some(loaded.brain);
                self.brief = loaded.brief;
                self.plans = loaded.plans;
                self.approved = loaded.previews;
                self.report = loaded.report;
                self.pictures = loaded.pictures;
                self.selected = 0;
                self.clean = false;
                self.query.clear();
                self.filter = None;
                self.matches.clear();
                self.player.reset();
                self.note(format!(
                    "Found {} media files and {} script lines.",
                    self.lib.media.len(),
                    self.lib.lines.len()
                ));
                if self.lib.missing().count() > 0 {
                    self.note("Some lines need a shot. Choose what to do in the brief.");
                }
            }
            Message::Indexing(p) => {
                self.progress = (
                    format!("Indexing {}  ·  {} of {}", p.name, p.done, p.total),
                    p.done as f32 / p.total as f32,
                )
            }
            Message::Progress(e) => {
                self.progress = (format!("{}  ·  {}", e.id, e.stage), e.fraction)
            }
            Message::Search(q, hits) => {
                if self.query == q {
                    self.matches = hits;
                }
            }
            Message::Style(card) => {
                self.cards.push(*card);
                self.style = self.cards.len() - 1;
                self.busy = None;
                self.note("Reference measured. Only style metrics will be used.");
            }
            Message::Agent(event) => self.agent_event(event),
            Message::Approve(text, tx) => {
                self.side = true;
                self.approval = Some((text, tx));
            }
            Message::Storyboards(plans) => {
                self.busy = None;
                self.step = 2;
                self.plans = plans;
                self.selected = 0;
                self.approved = false;
                self.report = None;
                self.note("Review the beats and approve your storyboards to render previews.");
            }
            Message::Previews => {
                if let Some(id) = self.editors.following.take()
                    && let Some(editor) = self.editors.tabs.get_mut(&1)
                {
                    editor.launch.document = Some(
                        editor
                            .launch
                            .root
                            .join(format!("craft/film/{id}-preview.fcproj")),
                    );
                }
                self.busy = None;
                self.step = 3;
                self.approved = true;
                self.player.reset();
                self.note("The previews are ready to compare.");
            }
            Message::Exported(output) => {
                self.busy = None;
                self.step = 4;
                self.report = Some(output);
                self.note("The finished movies, captions and covers are ready.");
            }
            Message::Info(text) => self.status = text,
            Message::Error(text) => {
                if self.editors.following.take().is_some() {
                    self.live = false;
                    self.note(
                        "Live mode stopped. Save any open work in Video and retry from Studio.",
                    );
                }
                self.busy = None;
                self.paused = false;
                self.approval = None;
                if self.manager.stop.cancelled() {
                    self.status = "Stopped. Your saved edits are still here.".into();
                } else {
                    self.error = Some(text);
                }
            }
            Message::PreviewFrame(slot, serial, frame) => self.player.receive(slot, serial, frame),
            Message::UpdatedLibrary(lib) => {
                self.lib = lib;
                self.note("Script matched to recorded words.");
            }
        }
    }
    fn agent_event(&mut self, event: Event) {
        match event {
            Event::Connected(name) => self.note(format!("{name} connected")),
            Event::Message(s) => {
                if !s.trim().is_empty() {
                    self.note(s.trim());
                }
            }
            Event::Tool { title, status } if status == "in_progress" || status == "pending" => {
                let (fraction, verb) = match title.rsplit('.').next().unwrap_or("") {
                    "summary" => (0.12, "Checking media"),
                    "script_coverage" => (0.2, "Matching script lines"),
                    "get_brief" => (0.25, "Reading the brief"),
                    "plan_versions" | "prepare_versions" => (0.4, "Choosing shots"),
                    "write_plan" => (0.7, "Saving storyboards"),
                    "preview" => (0.45, "Making previews"),
                    "export" => (0.62, "Rendering the movies"),
                    "inspect" => (0.92, "Checking editor projects"),
                    _ => return,
                };
                self.note(verb);
                self.progress = (verb.into(), fraction);
            }
            _ => {}
        }
    }
    fn input(&mut self, ctx: &Context) {
        let paths = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect::<Vec<_>>()
        });
        if !paths.is_empty() {
            let mode = if self.project.is_some()
                && paths.len() == 1
                && paths[0]
                    .extension()
                    .is_some_and(|s| s == "md" || s == "txt")
            {
                Picker::Script
            } else {
                Picker::Files
            };
            self.pick(mode, paths);
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.dialog = None;
        }
        let keys = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (i, key) in keys.into_iter().enumerate() {
            if let Some(&tab) = self.available.get(i)
                && ctx.input(|input| {
                    (input.modifiers.command || input.modifiers.ctrl) && input.key_pressed(key)
                })
            {
                self.switch(tab);
            }
        }
    }
}
impl eframe::App for Studio {
    fn raw_input_hook(&mut self, _ctx: &Context, raw: &mut egui::RawInput) {
        if let Some(test) = &mut self.smoke {
            test.input(raw);
        }
    }
    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.editors.geometry(frame, ctx);
    }
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let tick = Instant::now();
        let indexing = self.busy == Some(Busy::Index);
        let ctx = ui.ctx().clone();
        while let Ok(event) = self.rx.try_recv() {
            self.receive(event);
        }
        self.input(&ctx);
        self.editor_input(&ctx);
        if ctx.input(|i| i.modifiers.command && i.modifiers.shift && i.key_pressed(Key::L)) {
            self.t = Palette::new(!self.t.light);
            self.t.apply(&ctx);
        }
        self.chrome(ui);
        self.editors.hide_except(if self.dialog.is_some() {
            0
        } else {
            self.persona
        });
        if self.busy.is_some() || self.smoke.is_some() {
            ctx.request_repaint_after(Duration::from_millis(6));
        }
        if self.first_frame.is_none() {
            self.first_frame = Some(self.started.elapsed().as_secs_f64() * 1000.);
        }
        if let Some(mut smoke) = self.smoke.take() {
            smoke.tick(ui, self, indexing, tick.elapsed(), frame);
            self.smoke = Some(smoke);
        }
    }
    fn on_exit(&mut self) {
        self.stop();
        self.editors.close_all();
    }
}
