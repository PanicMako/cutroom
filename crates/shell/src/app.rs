use crate::{
    Options,
    player::Player,
    smoke::Smoke,
    worker::{Brain, Bus, EditTask, Import, Message, Picker},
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
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};
use ui_kit::{PERSONAS, Palette};

/// Only direct the user back to missing footage before a storyboard exists.
/// The loader has already checked both the preview and export against the cut.
fn project_hint(versions: usize, approved: bool, exported: bool, missing: bool) -> Option<String> {
    if versions == 0 {
        return missing.then(|| "Some lines need a shot. Choose what to do in the brief.".into());
    }
    let noun = if versions == 1 { "version" } else { "versions" };
    let next = if exported {
        "Open Export to see your movies."
    } else if approved {
        "Open Review to play your previews."
    } else {
        "Check the storyboards in Versions before rendering."
    };
    Some(format!("Restored {versions} {noun}. {next}"))
}

#[test]
fn reopened_edits_follow_the_latest_valid_render() {
    assert_eq!(project_hint(0, false, false, false), None);
    assert!(
        project_hint(0, false, false, true)
            .unwrap()
            .contains("brief")
    );
    assert!(
        project_hint(1, false, false, true)
            .unwrap()
            .contains("1 version. Check")
    );
    assert!(
        project_hint(2, true, false, true)
            .unwrap()
            .contains("Open Review")
    );
    assert_eq!(
        project_hint(5, true, true, true).unwrap(),
        "Restored 5 versions. Open Export to see your movies."
    );
}

// A fast press and release can arrive in the same frame. Read the modifier
// snapshot on the press, including Shift for redo, even if all keys are up now.
pub(crate) fn shortcut(ctx: &Context, key: Key, shift: bool) -> bool {
    ctx.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: pressed, pressed: true, repeat: false, modifiers, ..
                } if *pressed == key && modifiers.shift == shift
                    && !modifiers.alt && (modifiers.command || modifiers.ctrl)
            )
        })
    })
}

#[test]
fn quick_shortcuts_remember_the_modifiers_at_key_down() {
    use egui::{Event, Modifiers, RawInput};
    let context = Context::default();
    let press = |key, modifiers| Event::Key {
        key,
        modifiers,
        pressed: true,
        repeat: false,
        physical_key: None,
    };
    for command in [Modifiers::COMMAND, Modifiers::CTRL] {
        let mut input = RawInput::default();
        for (key, shift) in [
            (Key::O, false),
            (Key::M, false),
            (Key::Num2, false),
            (Key::Z, true),
            (Key::Comma, false),
            (Key::L, true),
        ] {
            let modifiers = Modifiers { shift, ..command };
            input.events.extend([
                Event::ModifiersChanged(modifiers),
                press(key, modifiers),
                Event::Key {
                    key,
                    modifiers,
                    pressed: false,
                    repeat: false,
                    physical_key: None,
                },
                Event::ModifiersChanged(Modifiers::NONE),
            ]);
        }
        input.events.push(press(Key::Num1, Modifiers::NONE));
        input.events.push(press(
            Key::Num3,
            Modifiers {
                alt: true,
                ..command
            },
        ));
        let mut frame = context.run_ui(input, |ui| {
            let ctx = ui.ctx();
            assert_eq!(ctx.input(|i| i.modifiers), Modifiers::NONE);
            for key in [Key::O, Key::M, Key::Num2, Key::Comma] {
                assert!(shortcut(ctx, key, false));
            }
            for key in [Key::Z, Key::L] {
                assert!(shortcut(ctx, key, true));
                assert!(!shortcut(ctx, key, false));
            }
            assert!(!shortcut(ctx, Key::Num1, false));
            assert!(!shortcut(ctx, Key::Num3, false));
        });
        // This input-only test has no renderer to consume the initial font atlas.
        frame.textures_delta.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    Chat,
    Editor,
    Hook,
    Review,
    Index,
    Plan,
    Render,
    Export,
    Install,
    Style,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    Pending(crate::workspace::Pending),
    Checking,
    Unsaved(usize),
    Revert,
    Cuts,
    Documents,
    Sound,
    Narration,
    Exports,
    Brand,
    Styles,
    Library,
    Script,
    Hooks,
    Save,
    Mix,
    History,
    Appearance,
    Shortcuts,
    Speech,
    Projects,
    Agents,
    Store,
    Needs,
    About,
}
pub struct Studio {
    pub editors: crate::editors::Editors,
    pub sheets: crate::sheets::Sheets,
    pub workspace: crate::workspace::Workspace,
    pub board_changes: crate::storyboards::Changes,
    pub store: crate::modules::Store,
    pub t: Palette,
    pub preferences: crate::appearance::Preferences,
    pub docks: crate::panels::Docks,
    pub toolbar: Option<ui_kit::Toolbar>,
    pub workflow: Option<ui_kit::Workflow>,
    pub pro: bool,
    pub side: bool,
    pub persona: usize,
    pub step: usize,
    pub dialog: Option<Dialog>,
    pub previous_focus: Option<Option<egui::Id>>,
    pub live: bool,
    pub available: Vec<usize>,
    pub project: Option<Project>,
    landing: Option<usize>,
    pub lib: Library,
    pub brain: Option<Brain>,
    pub pictures: HashMap<String, TextureHandle>,
    pub covers: Vec<TextureHandle>,
    pub plans: Vec<EditPlan>,
    pub brief: Brief,
    pub planned: Option<crate::brief::Planned>,
    pub narration: crate::narration::Narration,
    pub selected: usize,
    pub approved: bool,
    pub ready: Vec<String>,
    pub report: Option<Report>,
    pub exports: Option<crate::exports::Viewer>,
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
    pub agent_checks: HashMap<String, crate::chat::AdapterStatus>,
    pub catalog: Vec<Entry>,
    pub agent: String,
    pub agent_query: String,
    pub chat: crate::chat::Conversation,
    pub query: String,
    pub find_take: bool,
    pub matches: Vec<Hit>,
    pub filter: Option<Bin>,
    pub clean: bool,
    pub creative: crate::creative::Creative,
    pub style: usize,
    pub cards: Vec<style_lib::StyleCard>,
    pub player: Player,
    pub comment: String,
    pub review: crate::review::Review,
    pub taste: style_lib::Taste,
    pub smoke: Option<Smoke>,
    pub started: Instant,
    pub first_frame: Option<f64>,
}
impl Studio {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Options, start: Instant) -> Self {
        let ctx = &cc.egui_ctx;
        ui_kit::fonts(ctx);
        let (tx, rx) = mpsc::channel();
        let bus = Bus {
            ctx: ctx.clone(),
            tx,
        };
        let (mut preferences, t, layout, docks) =
            crate::appearance::Preferences::open(bus.clone(), args.light);
        t.apply(ctx);
        if let Some(path) = args.output {
            // A launch argument is temporary and never changes the saved preference.
            preferences.destination = crate::projects::Destination::Automatic(Some(path));
        }
        let checking = args.embed_check.is_some() || args.single_window_check.is_some();
        let scripted = cfg!(feature = "gpu-tests")
            && (args.smoke.is_some() || args.tools_check.is_some() || checking);
        let smoke = args
            .single_window_check
            .map(Smoke::single_window)
            .or_else(|| args.embed_check.map(Smoke::embed))
            .or_else(|| args.tools_check.map(Smoke::tools))
            .or_else(|| {
                args.default_check
                    .map(|dir| Smoke::defaults(dir, args.path.is_some()))
            })
            .or_else(|| args.smoke.map(Smoke::new));
        let agent = if scripted {
            "mock"
        } else if preferences.agent == "rules" {
            "rules"
        } else {
            "auto"
        }
        .into();
        let mut studio = Self {
            sheets: Default::default(),
            editors: crate::editors::Editors::new(
                checking,
                args.on_demand,
                cc.wgpu_render_state.clone(),
            ),
            workspace: Default::default(),
            board_changes: Default::default(),
            t,
            preferences,
            toolbar: None,
            workflow: None,
            pro: args.pro || layout.pro,
            side: docks.0[0].visible(crate::panels::Tab::Agent),
            docks,
            persona: 0,
            step: 0,
            dialog: None,
            previous_focus: None,
            live: false,
            available: vec![0],
            store: Default::default(),
            project: None,
            landing: None,
            lib: Library::default(),
            brain: None,
            pictures: HashMap::new(),
            covers: vec![],
            plans: vec![],
            brief: Brief::default(),
            planned: None,
            narration: Default::default(),
            selected: 0,
            approved: false,
            ready: vec![],
            report: None,
            exports: None,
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
            agent_checks: HashMap::new(),
            catalog: vec![],
            agent,
            agent_query: String::new(),
            chat: Default::default(),
            query: String::new(),
            find_take: false,
            matches: vec![],
            filter: None,
            clean: false,
            creative: Default::default(),
            style: 0,
            cards: style_lib::starters().into_iter().collect(),
            player: Player::default(),
            comment: String::new(),
            review: Default::default(),
            taste: Default::default(),
            smoke,
            started: start,
            first_frame: None,
        };
        studio.bus.do_work(
            "The module list could not load. Check your application data folder.",
            |bus| bus.inventory(None, None),
        );
        studio.bus.do_work(
            "Agent discovery is unavailable. Choose Offline auto-edit or refresh the agent list.",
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
            #[cfg(feature = "gpu-tests")]
            "mock" => "Scripted agent",
            "rules" => crate::chat::OFFLINE,
            "auto" => "Set up agent",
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
            self.chat.note(&text);
            self.notes.push(text);
        }
    }
    pub fn start(&mut self, job: Busy, text: &str) {
        self.error = None;
        self.status.clear();
        self.busy = Some(job);
        self.paused = false;
        self.progress = (text.into(), 0.);
        self.manager = Manager::default();
        let bus = self.bus.clone();
        self.queue = Queue::new(move |event| bus.send(Message::Progress(event)));
        if job != Busy::Chat {
            self.note(text);
        }
    }
    pub fn import(&mut self, paths: Vec<PathBuf>) {
        self.request_import(Import::Files(paths));
    }
    pub fn request_import(&mut self, request: Import) {
        let paths = request.paths();
        if !paths.is_empty() && paths.iter().all(|p| media_brain::reference_path(p)) {
            self.error = Some(
                "Choose your original footage here. Add references in Brief under Style library."
                    .into(),
            );
            return;
        }
        if self.busy.is_some() || paths.is_empty() || !self.check_drafts(true) {
            return;
        }
        self.protect_documents(crate::documents::Transition::Project(request));
    }
    pub(crate) fn begin_import(&mut self, request: Import) {
        self.live = false;
        self.use_quick_tools();
        self.editors.following = None;
        self.editors.seek = None;
        self.editors.deferred.clear();
        self.editors.revert_video = false;
        let sessions = self.editors.tabs.drain().map(|(_, e)| e).collect();
        self.landing = (self.project.is_none() && self.persona != 0).then_some(self.persona);
        self.switch(0);
        self.step = 0;
        self.notes.clear();
        self.chat = Default::default();
        let opening = matches!(request, Import::Saved(_))
            || matches!(request.paths(), [p] if p.extension().is_some_and(|s| s == "cutroom"));
        self.start(
            Busy::Index,
            if opening {
                "Opening project"
            } else {
                "Organizing footage"
            },
        );
        self.bus.import(
            request,
            self.preferences.destination.clone(),
            self.agent.clone(),
            self.manager.stop.clone(),
            sessions,
            self.preferences.speech,
        );
    }
    pub fn submit(&mut self, action: Action) {
        if self.busy.is_some() {
            return;
        }
        if !self.agent_ready() {
            self.dialog = Some(Dialog::Agents);
            return;
        }
        // Approval saves storyboard edits itself. Other actions may replace
        // the plans and must offer a way back to every unsaved change.
        if action == Action::Preview {
            if let Some(pending) = self.workspace.pending_cut() {
                self.dialog = Some(Dialog::Pending(pending));
                return;
            }
            if let Some(i) = self
                .plans
                .iter()
                .position(|p| p.validate(&self.lib).is_err())
            {
                self.selected = i;
                self.step = 2;
                self.error = Some(format!(
                    "Check V{} for empty captions or titles and invalid shot lengths, then approve again.",
                    i + 1
                ));
                return;
            }
        } else if !self.check_drafts(false) {
            return;
        }
        let Some(mut p) = self.project.clone() else {
            return;
        };
        if matches!(action, Action::Preview | Action::Export) {
            if self.revised_brief() {
                self.step = 1;
                return;
            }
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
                if self.brief.look().validate().is_err() {
                    self.error = Some(
                        "Check the fonts and colors in your brand kit, then try again.".into(),
                    );
                    self.dialog = Some(Dialog::Brand);
                    return;
                }
                let Ok(blend) = self.blended() else {
                    self.error = Some("Choose another style or adjust the blend.".into());
                    return;
                };
                self.start(Busy::Plan, "Planning the storyboards");
                p.settings.brief = self.brief_summary();
                self.brief.style = Some(blend);
            }
            Action::Preview => {
                self.start(Busy::Render, "Rendering the approved stories");
                self.ready.clear();
                self.player.reset();
            }
            Action::Export => self.start(Busy::Export, "Exporting the finished cuts"),
            Action::Comment(_) | Action::All => return,
        }
        let task = self.edit_task(p, action);
        if self.live && action == Action::Preview && !self.approved && self.available.contains(&1) {
            self.switch(1);
            self.editors.full = Some(1);
            self.editors.pending = Some(task);
            self.note("Opening the selected storyboard in Video.");
        } else {
            self.bus.run(task);
        }
    }
    pub fn edit_task(&self, p: Project, action: Action) -> EditTask {
        EditTask {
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
        if persona > 0 && !self.pro {
            self.pro = true;
            self.preferences.layout(self.pro, self.side);
        }
        if self.persona != persona {
            self.player.suspend();
        }
        self.persona = persona;
        self.side = self.dock().visible(crate::panels::Tab::Agent);
        self.dialog = None;
        if persona != 0 && !self.editors.on_demand && !self.workspace.has_draft(self.selected) {
            self.editors.full = Some(persona);
        }
        self.bus
            .ctx
            .send_viewport_cmd(egui::ViewportCommand::Title(crate::title(
                if self.smoke.is_some() && !self.editors.check {
                    "Interface test"
                } else {
                    PERSONAS[persona]
                },
            )));
    }
    pub fn can_step(&self, n: usize) -> bool {
        match n {
            0 => true,
            1 => self.project.is_some(),
            2 => !self.plans.is_empty() && !self.revised_brief(),
            3 | 4 => self.approved && !self.revised_brief(),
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
        if matches!(
            picker,
            Picker::Logo | Picker::Lut | Picker::Voice | Picker::Script
        ) && media_brain::reference_path(&paths[0])
        {
            self.error = Some("Choose your own file outside the reference folder. Use Style library to measure references.".into());
            return;
        }
        match picker {
            Picker::Catalog => {
                self.dialog = Some(Dialog::Store);
                self.store.page = crate::modules::Page::Updates;
                self.store.updates.locate(&self.bus, paths[0].clone());
            }
            Picker::Destination => {
                self.preferences.set_destination(Some(paths[0].clone()));
                self.dialog = Some(Dialog::Projects);
            }
            Picker::Voice => {
                if self.dialog == Some(Dialog::Narration) {
                    self.narration.select(paths[0].clone());
                }
            }
            Picker::Style
            | Picker::StyleFolder
            | Picker::Logo
            | Picker::Lut
            | Picker::Analytics => self.creative_pick(picker, paths),
            Picker::Script => {
                if self.busy.is_some() || !self.check_drafts(false) {
                    return;
                }
                let Some(project) = self.project.clone() else {
                    return;
                };
                self.start(Busy::Style, "Matching the script to your takes");
                self.bus.do_work(
                    "The script could not be loaded. Choose a readable text file.",
                    move |bus| {
                        anyhow::ensure!(
                            media_brain::can_import(&paths[0]),
                            "Choose your own script."
                        );
                        crate::creative::store_script(
                            &project,
                            &fs::read_to_string(&paths[0])?,
                            bus,
                        )
                    },
                );
            }
            Picker::Open => self.request_import(Import::Saved(paths[0].clone())),
            _ => self.import(paths),
        }
    }
    fn receive(&mut self, msg: Message) {
        match msg {
            Message::Updates(result) => {
                self.store.updates.receive(result);
                self.store.updates.refresh_inventory(&self.store.rows);
            }
            Message::EditorClosed { tab, replace } => {
                self.busy = None;
                if replace && self.persona == tab {
                    self.open_editor();
                } else {
                    self.note(format!("Restored the saved {} document.", PERSONAS[tab]));
                }
            }
            Message::Levels(text) => {
                self.status = text;
                self.busy = None;
            }
            Message::Published => {
                self.busy = None;
                self.player.reset();
                self.status =
                    "Updated the linked export. Previous files are in renders/revisions.".into();
                self.note("Published the saved editor changes.");
            }
            Message::Edition(path) => {
                self.narration.finished = Some(path);
                self.busy = None;
                self.note("Saved a new edition alongside the original movie.");
            }
            #[cfg(feature = "translations")]
            Message::Translated(text) => {
                self.narration.request.captions = text;
                self.busy = None;
                self.note("Review the translated lines before exporting.");
            }
            Message::Inventory(inv) => self.store_loaded(inv),
            Message::Documents(required) => self.store.required = required,
            Message::Taste(taste) => {
                if let Some(my_style) = self.cards.get_mut(4) {
                    *my_style = taste.card.clone();
                }
                self.taste = *taste;
            }
            Message::Saved(collection) => {
                self.creative.saved = collection;
                self.busy = None;
                self.note("Saved to My templates. You can use it on the next project.");
            }
            Message::Logo(lib, key, texture) => {
                if let Some(media) = lib.media.iter().find(|m| m.sha256 == key) {
                    self.pictures.insert(media.id.clone(), texture);
                }
                self.lib = lib;
                self.brief.brand.logo = Some(key);
                self.brief.brand.use_logo = true;
                if self.busy == Some(Busy::Style) {
                    self.busy = None;
                }
            }
            Message::Lut(key) => {
                self.brief.brand.lut = Some(key);
                self.brief.brand.grade = planner::Grade::Imported;
                self.busy = None;
            }
            Message::DropOffs(drops) => {
                self.creative.drops = drops;
                self.busy = None;
                if self.creative.drops.is_empty() {
                    self.note("Retention stayed within five points between measurements.");
                } else if self.creative.drops.first().is_some_and(|s| s.at_s <= 3.)
                    && let Some(i) = self.creative.hooks.iter().position(|h| h.words.is_empty())
                {
                    self.creative.current_hook = i;
                    self.note("Viewers dropped off early. Hook lab suggests starting with a visual demonstration.");
                }
            }
            Message::Hook(preview) => {
                self.creative.preview = Some(preview);
                self.creative.player.reset();
                self.creative.player.seek(0.);
                self.creative.player.muted = self.smoke.is_some();
                self.creative.player.playing = self.dialog == Some(Dialog::Hooks);
                self.busy = None;
            }
            Message::Revisions(review) => self.review = review,
            Message::CommentSaved(number) => {
                self.comment.clear();
                self.note(format!("Saved comment {number}. Checking this shot."));
            }
            Message::Reviewed(update) => {
                self.apply_review(*update);
                self.busy = None;
            }
            Message::Agents(agents) => self.discovered(agents),
            Message::AgentChecked(agent, info) => self.agent_checked(agent, info),
            Message::Catalog(entries) => {
                self.catalog = entries
                    .into_iter()
                    .filter(|a| !matches!(a.id.as_str(), "mock" | "mock-agent" | "auto" | "rules"))
                    .collect()
            }
            Message::Installed(agent) => {
                // Installation is independent of consent to send project text.
                // Keep the picker open so the user can test and select the adapter.
                self.catalog.clear();
                self.agent_query.clear();
                self.agent_checks.remove(&agent.id);
                self.status =
                    "Adapter installed. Check the connection and choose Select to use it.".into();
                self.busy = None;
                self.bus.do_work("Refresh the local agent list.", |bus| {
                    bus.inventory(None, None)?;
                    bus.send(Message::Agents(acp_client::discover()?));
                    Ok(())
                });
            }
            Message::Choose(mode) => self.sheets.request(mode),
            Message::Picked(mode, paths) => self.pick(mode, paths),
            Message::Loaded(loaded) => {
                self.busy = None;
                self.step = 0;
                self.live = false;
                self.ready.clear();
                self.editors.tabs.clear();
                self.editors.retired.clear();
                self.editors.full = None;
                self.editors.seek = None;
                self.editors.graphic = 0;
                self.editors.cover = 0;
                self.workspace = Default::default();
                self.board_changes = Default::default();
                self.workspace.artwork = loaded.artwork;
                self.workspace.covers = loaded.designs;
                self.store.required = loaded.required;
                self.preferences.remember(&loaded.project.root);
                self.project = Some(loaded.project);
                self.check_requirements();
                self.lib = loaded.library;
                self.brain = Some(loaded.brain);
                self.brief = loaded.brief;
                if !loaded.review.summary.is_empty() {
                    self.note(loaded.review.summary);
                }
                self.plans = loaded.review.plans;
                self.review = loaded.review.review;
                self.approved = loaded.review.ready;
                self.report = loaded.review.report;
                self.covers = loaded.covers;
                self.taste = loaded.local.taste;
                self.creative = loaded.local.creative;
                self.narration = Default::default();
                self.cards = loaded.local.cards;
                self.style = 0;
                if let Some(card) = self.brief.style.clone() {
                    self.select_card(card);
                }
                self.remember_brief();
                self.comment.clear();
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
                let missing = self.lib.missing().next().is_some();
                if let Some(hint) = project_hint(
                    self.plans.len(),
                    self.approved,
                    self.report.is_some(),
                    missing,
                ) {
                    self.note(hint);
                }
                if let Some(tab) = self.landing.take()
                    && self.persona == 0
                    && self.available.contains(&tab)
                    && self.dialog.is_none()
                    && self.pro
                {
                    self.switch(tab);
                }
            }
            Message::Indexing(p) => {
                self.progress = (
                    format!("Indexing {}  ·  {} of {}", p.name, p.done, p.total),
                    p.done as f32 / p.total as f32,
                )
            }
            Message::Progress(e) => {
                if self.busy == Some(Busy::Render)
                    && e.stage == "Preview ready"
                    && !self.ready.contains(&e.id)
                {
                    self.note(format!("{} is ready to review.", e.id.to_uppercase()));
                    self.ready.push(e.id.clone());
                    if self.persona == 0
                        && self
                            .plans
                            .get(self.selected)
                            .is_some_and(|p| self.ready.contains(&p.id))
                    {
                        self.step = 3;
                    }
                }
                self.progress = (format!("{}  ·  {}", e.id, e.stage), e.fraction)
            }
            Message::Search(q, hits) => {
                if self.query == q {
                    self.matches = hits;
                }
            }
            Message::Style(card) => {
                self.select_card(*card);
                self.busy = None;
                self.note("Reference measured. Only style metrics will be used.");
            }
            Message::Agent(event) => self.agent_event(event),
            Message::ChatTool(name, status) => self.chat.tool(&name, status),
            Message::ChatReview(change) => {
                let (settings, brief, update) = *change;
                if let Some(project) = &mut self.project {
                    project.settings = settings;
                }
                let changed = self.plans != update.plans;
                self.brief = brief;
                self.apply_review(update);
                self.remember_brief();
                if changed {
                    self.board_changes = Default::default();
                    self.ready.clear();
                    self.step = 2;
                    self.status = "Review the changed storyboard in Versions.".into();
                }
            }
            Message::ChatFinished => {
                self.busy = None;
                self.paused = false;
                self.approval = None;
                self.chat.finish();
                if self.manager.stop.cancelled() {
                    self.status = "Stopped. Your saved edits are still here.".into();
                    self.note("Request stopped.");
                }
            }
            Message::Approve(text, tx) => {
                if self.manager.stop.cancelled() || self.busy.is_none() {
                    let _ = tx.send(false);
                    return;
                }
                self.show_tab(crate::panels::Tab::Agent);
                self.dialog = None;
                self.approval = Some((text, tx));
            }
            Message::Storyboards(plans) => {
                self.busy = None;
                self.board_changes = Default::default();
                self.workspace.reset_plans();
                self.step = 2;
                self.plans = plans;
                self.remember_brief();
                self.selected = 0;
                self.approved = false;
                self.report = None;
                self.note("Review the beats and approve your storyboards to render previews.");
            }
            Message::BoardSaved(index) => self.board_changes.saved(index),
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
                if self.player.second == self.selected && self.plans.len() > 1 {
                    self.player.second = usize::from(self.selected == 0);
                }
                self.note("The previews are ready to compare.");
            }
            Message::Covers(covers) => self.covers = covers,
            Message::ArtworkSaved(app, doc) => {
                self.workspace.artwork.saved(app, doc);
                self.busy = None;
                let text = if app == craft_adapter::App::Vector {
                    "Saved editable artwork, SVG and PNG. Choose Logo to use it in your brand kit."
                } else {
                    "Saved the editable scene, poster and movie. Choose Scenes to show the files."
                };
                self.status = text.into();
                self.note(text);
            }
            Message::CoverSaved(i, preview, texture, choice) => {
                self.workspace.covers.saved(i, preview, texture, *choice);
                self.busy = None;
                self.note(format!("Saved cover {} and its editable layers.", i + 1));
            }
            Message::Exported(output) => {
                self.busy = None;
                self.step = 4;
                self.report = Some(output);
                self.note("The finished movies, captions and covers are ready.");
            }
            Message::Info(text) => self.status = text,
            Message::Error(text) => {
                self.chat.finish();
                if self.busy == Some(Busy::Plan) {
                    self.approved = false;
                    self.plans.clear();
                    self.report = None;
                    self.planned = None;
                    self.step = 1;
                }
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
            Message::UpdatedLibrary(lib) => {
                self.board_changes = Default::default();
                self.workspace.reset_plans();
                self.creative.hooks = planner::hooks(&lib);
                self.creative.current_hook = 0;
                self.creative.preview = None;
                self.brief.hook = None;
                self.brief.hook_line = None;
                self.brief.missing_lines.clear();
                self.busy = None;
                self.approved = false;
                self.report = None;
                self.plans.clear();
                self.planned = None;
                self.step = 1;
                self.lib = lib;
                self.note("Script matched to recorded words.");
            }
        }
    }
    fn apply_review(&mut self, update: crate::review::Update) {
        let time = self.player.time;
        let second = self.player.second;
        let compare = self.player.compare;
        if self.plans != update.plans || !self.approved {
            self.player.reset();
            self.player.time = time;
            self.player.second = second;
            self.player.compare = compare;
            self.workspace.discard_changed(&update.plans);
        }
        self.review = update.review;
        self.approved = update.ready;
        self.report = update.report;
        self.plans = update.plans;
        self.selected = self.selected.min(self.plans.len().saturating_sub(1));
        if !update.summary.is_empty() {
            self.note(update.summary);
        }
    }
    fn agent_event(&mut self, event: Event) {
        if self.busy == Some(Busy::Chat) {
            if let Event::Message(text) = event {
                self.chat.stream(&text, true);
            }
            return;
        }
        match event {
            Event::Connected(name) => self.note(format!("{name} connected")),
            Event::Message(s) => self.chat.stream(&s, false),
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
                    "get_comments" => (0.18, "Reading your feedback"),
                    "suggest_edit" => (0.35, "Finding a change for this shot"),
                    "resolve_comment" => (0.53, "Saving the edit and its changes"),
                    _ => return,
                };
                self.note(verb);
                self.progress = (verb.into(), fraction);
            }
            _ => {}
        }
    }
    fn input(&mut self, ctx: &Context) {
        // A running job or an in-app modal must never trap the host window.
        if shortcut(ctx, Key::M, false) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            return;
        }
        if (ctx.input(|i| i.viewport().close_requested()) || shortcut(ctx, Key::Q, false))
            && !self.editors.exit_confirmed
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.busy.is_some() {
                self.status =
                    "A task is still running. Stop it or wait for it to finish before quitting."
                        .into();
            } else if self.check_drafts(true) {
                self.protect_documents(crate::documents::Transition::Quit);
            }
            return;
        }
        if self.editors.guard.is_some() {
            return;
        }
        let paths = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect::<Vec<_>>()
        });
        if !paths.is_empty() {
            let mode = if self.dialog == Some(Dialog::Narration) {
                Picker::Voice
            } else if self.dialog == Some(Dialog::Styles) {
                Picker::Style
            } else if self.project.is_some()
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
        if self.dialog.is_some() {
            return;
        }
        if self.command_shortcuts(ctx) {
            return;
        }
        if self.busy.is_none() && shortcut(ctx, Key::O, false) {
            self.dialog = Some(Dialog::Projects);
            return;
        }
        let redo = shortcut(ctx, Key::Z, true);
        if !ctx.egui_wants_keyboard_input() && (redo || shortcut(ctx, Key::Z, false)) {
            self.restore_edit(redo);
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
                && shortcut(ctx, key, false)
            {
                self.switch(tab);
            }
        }
    }
}
impl eframe::App for Studio {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        if let Some(test) = &mut self.smoke {
            // The title bar remains usable during a diagnostic. A real close
            // interrupts the disposable run. Scripted closes below still test
            // the production guard.
            if raw.viewport().close_requested() {
                self.editors.exit_confirmed = true;
                return;
            }
            test.input(raw);
        }
        if self.full_editor()
            && !self.sheets.active()
            && self.dialog.is_none()
            && !egui::Popup::is_any_open(ctx)
            && let Some(editor) = self.editors.tabs.get(&self.persona)
            && matches!(
                editor.status().phase,
                craft_host::Phase::Starting | craft_host::Phase::Ready
            )
        {
            self.editors
                .compositor
                .route(self.persona, editor, raw, ctx);
        }
    }
    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.editors.geometry(frame, ctx);
        // eframe can process a native close while minimized without painting.
        // Always veto this first turn and restore the host for any save prompt.
        if !self.editors.exit_confirmed && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.editors.minimized {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            }
        }
        // Give eframe permission to capture this real window while another
        // app covers it. Never raise, activate, move Spaces or unminimize it.
        if self.smoke.is_some() && !self.editors.minimized {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint_after(Duration::from_millis(12));
        }
    }
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let tick = Instant::now();
        let indexing = self.busy == Some(Busy::Index);
        let ctx = ui.ctx().clone();
        while let Ok(event) = self.rx.try_recv() {
            self.receive(event);
        }
        if !self.sheets.active() {
            self.input(&ctx);
        }
        self.poll_documents(&ctx);
        self.editor_input(&ctx);
        self.editor_sheets(frame);
        self.prewarm(&ctx);
        if !self.sheets.active() && self.editors.guard.is_none() && shortcut(&ctx, Key::L, true) {
            self.change_appearance(ui_kit::Appearance {
                light: !self.t.light,
                ..self.t.appearance()
            });
        }
        if !self.sheets.active()
            && self.editors.guard.is_none()
            && shortcut(&ctx, Key::Comma, false)
        {
            self.dialog = Some(Dialog::Appearance);
        }
        if self.uses_player()
            && self.dialog.is_none()
            && !ctx.egui_wants_keyboard_input()
            && ctx.input(|i| i.key_pressed(Key::Space))
        {
            self.player.playing = !self.player.playing;
        }
        self.chrome(ui);
        self.sheets.draw(&ctx, self.t);
        if !self.uses_player() {
            self.player.suspend();
        } else if self.dialog.is_some() {
            self.player.playing = false;
        }
        if self.dialog != Some(Dialog::Hooks) {
            self.creative.player.suspend();
        }
        if self.dialog != Some(Dialog::Exports) {
            self.exports = None;
        }
        self.update_session_visibility();
        if self.busy.is_some() || self.smoke.is_some() {
            ctx.request_repaint_after(Duration::from_millis(6));
        }
        if self.first_frame.is_none() {
            self.first_frame = Some(self.started.elapsed().as_secs_f64() * 1000.);
        }
        if let Some(mut smoke) = self.smoke.take() {
            smoke.tick(ui, self, indexing, tick.elapsed(), frame);
            // Only the harness' final Close can retire its own disposable
            // documents. Scripted QuitRequest still exercises the real guard.
            if smoke.finished() && self.editors.check {
                self.editors.exit_confirmed = true;
            }
            self.smoke = Some(smoke);
        }
    }
    fn on_exit(&mut self) {
        self.stop();
        self.editors.close_all();
    }
}
