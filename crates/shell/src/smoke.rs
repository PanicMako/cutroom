//! Drive the real native event loop. Inputs go through the same egui events as
//! interactive use. The acceptance runner checks the resulting GPU readbacks.
use crate::{
    app::Studio,
    embed_check::{Check, Checks},
};
use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect, Shape, Ui};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

#[derive(Debug)]
struct DropPath(PathBuf);
impl egui::DroppedFile for DropPath {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, Copy)]
enum Step {
    DockProject,
    StretchProject,
    ReopenClean,
    #[cfg(target_os = "macos")]
    OwnedSheet,
    Window(usize, &'static str),
    ReadTool(&'static str),
    KillVideo,
    Capture(&'static str),
    Click(&'static str),
    #[cfg(feature = "gpu-tests")]
    CheckAdapter(&'static str),
    #[cfg(feature = "gpu-tests")]
    InstallAdapter(&'static str),
    Workflow(usize),
    Tool(usize),
    Scrub(u8),
    Type(&'static str),
    Plus,
    VersionMenu,
    Power(craft_adapter::App),
    Shortcut(Key),
    NewLine,
    Probe(Check),
    SavedEditor,
    Retired,
    Resize,
    Size(u16, u16),
    Minimize {
        shortcut: bool,
    },
    Move,
    QuitRequest,
    Drop,
    Recording,
}
enum Input {
    Project(PathBuf),
    Point(Pos2),
    Pointer(Pos2, bool),
    Text(&'static str),
    Key(Key, bool),
    NewLine(bool),
    QuitRequest,
    Drop,
    Recording,
}

pub struct Smoke {
    pub audit: crate::single_window::Audit,
    pub version_menu: Option<Rect>,
    dir: PathBuf,
    actions: VecDeque<Step>,
    checks: Checks,
    input: VecDeque<Input>,
    pending: Option<mpsc::Receiver<bool>>,
    settling: u8,
    shots: serde_json::Map<String, Value>,
    times: Vec<f64>,
    integration: Vec<f64>,
    was_indexing: bool,
    changed: Instant,
    dialog: Option<crate::app::Dialog>,
    dialog_changed: Instant,
    #[cfg(feature = "gpu-tests")]
    connection_rows: Vec<(String, Rect)>,
    done: bool,
    minimizing: Option<mpsc::Receiver<bool>>,
    minimized: bool,
}
impl Smoke {
    pub fn finished(&self) -> bool {
        self.done
    }
    #[cfg(feature = "gpu-tests")]
    pub fn record_gpu_frame(&mut self, elapsed: Duration) {
        self.integration.push(elapsed.as_secs_f64() * 1000.);
    }

    pub fn new(dir: PathBuf) -> Self {
        use Step::*;
        let actions = VecDeque::from([
            Capture("welcome"),
            Click("Menu"),
            Capture("menu-file"),
            Click("Edit"),
            Capture("menu-edit"),
            Shortcut(Key::ArrowRight),
            Capture("menu-view"),
            Click("Window"),
            Capture("menu-window"),
            Click("Help"),
            Capture("menu-help"),
            Shortcut(Key::Enter),
            Capture("shortcuts"),
            Shortcut(Key::Escape),
            Click("Menu"),
            Click("Help"),
            Click("About Cutroom"),
            Capture("about"),
            Shortcut(Key::Escape),
            Click("Menu"),
            Click("Help"),
            Click("Choose an agent…"),
            Capture("choose-agent"),
            Shortcut(Key::Escape),
            Click("Project"),
            Capture("project-dock"),
            DockProject,
            Capture("split-docks"),
            StretchProject,
            Capture("wide-dock"),
            Click("Activity"),
            Capture("activity-dock"),
            Shortcut(Key::A),
            Capture("collapsed-dock"),
            Shortcut(Key::A),
            Capture("restored-dock"),
            Shortcut(Key::Comma),
            Click("Reset layout"),
            Click("Reduce motion"),
            Capture("reduced"),
            Click("Done"),
            Shortcut(Key::A),
            Capture("hidden-agent"),
            Shortcut(Key::A),
            Shortcut(Key::Comma),
            Click("Reduce motion"),
            Click("Done"),
            Click("Save to · projects"),
            Capture("save-location"),
            Shortcut(Key::Escape),
            Click("Versions"),
            Capture("guide-drop"),
            Click("Versions"),
            Click("Pro"),
            Capture("studio"),
            Shortcut(Key::Comma),
            Capture("appearance"),
            Click("Teal"),
            Click("Done"),
            Capture("teal"),
            Shortcut(Key::Comma),
            Click("Violet"),
            Click("Done"),
            Capture("violet"),
            Shortcut(Key::Comma),
            Click("Amber"),
            Click("Done"),
            Capture("amber"),
            Shortcut(Key::Comma),
            Click("Rose"),
            Click("Done"),
            Capture("rose"),
            Shortcut(Key::Comma),
            Click("Blue"),
            Click("Done"),
            Size(980, 660),
            Capture("compact"),
            Click("Speech · English"),
            Click("Hindi"),
            Capture("compact-hindi"),
            Click("Auto-detect"),
            Capture("compact-detect"),
            Click("English"),
            Click("Done"),
            Shortcut(Key::Comma),
            Capture("compact-appearance"),
            Click("Done"),
            Click("Animation"),
            Capture("compact-animation"),
            Size(1300, 820),
            Shortcut(Key::Num2),
            Capture("video"),
            Shortcut(Key::Num3),
            Capture("motion"),
            Shortcut(Key::Num4),
            Capture("photo"),
            Shortcut(Key::Num5),
            Capture("sound"),
            Shortcut(Key::Num6),
            Capture("vector"),
            Shortcut(Key::Num7),
            Capture("animation"),
            Shortcut(Key::Num1),
            Plus,
            Capture("modules"),
            Click("Manage"),
            Capture("manage"),
            Size(980, 660),
            Capture("compact-manage"),
            Size(1300, 820),
            Click("Delete"),
            Capture("delete-editor"),
            Click("Cancel"),
            Click("Delete"),
            Click("Confirm uninstall"),
            Capture("editor-removed"),
            Click("Reinstall"),
            Capture("editor-reinstalled"),
            Power(craft_adapter::App::Video),
            Capture("editor-off"),
            Power(craft_adapter::App::Video),
            Capture("editor-on"),
            Click("Performance"),
            Click("After 10 sec"),
            Capture("session-settings"),
            Click("Agents"),
            Capture("agent-store"),
            Click("Updates"),
            Capture("updates"),
            Click("Check for updates"),
            Capture("verified-updates"),
            Click("Done"),
            Click("Simple"),
            Shortcut(Key::L),
            Capture("light"),
            Shortcut(Key::L),
            Drop,
            Capture("indexing"),
            Capture("footage"),
            Click("Talking head"),
            Capture("talking-heads"),
            Click("intro.mp4"),
            Capture("selected-take"),
            Click("Hide flagged"),
            Capture("unflagged"),
            Click("Show flagged"),
            Click("All"),
            Click("Pro"),
            Tool(1),
            Capture("sources"),
            Tool(4),
            Click("Duck music"),
            Capture("sound-settings"),
            Click("Done"),
            Tool(0),
            Click("Simple"),
            Click("Review"),
            Capture("guide-brief"),
            Click("Go to Brief"),
            Capture("via-guide"),
            Click("Drop"),
            Click("Continue to brief"),
            Capture("brief"),
            Click("−"),
            Capture("four-cuts"),
            Click("+"),
            Click("Script"),
            Capture("script"),
            Click("Write one for me from the footage"),
            Capture("inferred"),
            Click("Cancel"),
            Click("Brand kit"),
            Capture("brand"),
            Click("Done"),
            Click("Style library"),
            Capture("styles"),
            Click("Done"),
            Click("Hook lab"),
            Capture("hooks"),
            Click("Preview hook"),
            Capture("hook-preview"),
            Click("Let Studio choose"),
            Click("Plan versions"),
            Capture("versions"),
            Click("Ask about this cut…"),
            Type("Add a lower third to v2"),
            Capture("chat-draft"),
            Click("Send"),
            Capture("chat-approval"),
            Click("Decline"),
            Capture("chat-refused"),
            Click("Ask about this cut…"),
            Type("Add a lower third"),
            NewLine,
            Type("to v2"),
            Capture("chat-multiline"),
            Click("Send"),
            Capture("chat-pending"),
            Click("Stop"),
            Capture("chat-stopped"),
            Click("Edit request"),
            Capture("chat-edit-request"),
            Shortcut(Key::Backspace),
            Click("Ask about this cut…"),
            Type("Add a lower third to v2"),
            Shortcut(Key::Enter),
            Capture("chat-second"),
            Click("Allow once"),
            Capture("chat-edited"),
            Click("Ask about this cut…"),
            Type("Undo the chat edit"),
            Click("Send"),
            Capture("chat-undo"),
            Click("Allow once"),
            Capture("chat-restored"),
            Click("Clear chat"),
            Capture("chat-cleared"),
            Click("V5"),
            Capture("last-version"),
            Size(980, 660),
            Capture("compact-versions"),
            Click("V1"),
            Size(1300, 820),
            Click("Later"),
            Capture("reordered-board"),
            Drop,
            Capture("board-guard"),
            Click("Review changes"),
            Capture("board-returned"),
            Click("Reset version"),
            Capture("board-reset"),
            Click("Review"),
            Capture("guide-versions"),
            Click("Go to Versions"),
            Click("Approve and preview"),
            Capture("rendering"),
            Capture("review"),
            Workflow(2),
            Capture("back-to-versions"),
            Workflow(3),
            Click("At 00:00.60  ·  Try “faster here” or “use another take”"),
            Type("Faster here"),
            Click("Add comment"),
            Capture("commented"),
            Click("History"),
            Capture("history"),
            Click("Done"),
            Click("Undo"),
            Capture("undo"),
            Click("Redo"),
            Capture("redo"),
            Click("Mix and match"),
            Capture("mix"),
            Click("Apply mix"),
            Capture("mixed"),
            Click("Undo"),
            Click("Undo"),
            Capture("restored"),
            Click("Pick"),
            Click("Reject"),
            Capture("rated"),
            Click("Mute"),
            Click("Play"),
            Capture("playing"),
            Click("Pause"),
            Capture("paused"),
            Click("Choose export"),
            Capture("export"),
            Workflow(3),
            Workflow(4),
            Capture("via-export-step"),
            Click("Export movies"),
            Capture("exporting"),
            Capture("finished"),
            Click("Show exports"),
            Capture("viewer-wide"),
            Click("00:02.50    Where did your morning go?"),
            Capture("viewer-chapter"),
            Click("00:00.00    Make space for deep work."),
            Click("Mute"),
            Click("Play"),
            Capture("viewer-playing"),
            Click("Pause"),
            Scrub(50),
            Capture("viewer-scrub"),
            Click("Portrait"),
            Capture("viewer-tall"),
            Click("Cut 2"),
            Capture("viewer-second"),
            Click("Square"),
            Size(980, 660),
            Capture("viewer-square"),
            Click("Done"),
            Size(1300, 820),
            Click("Show publishing copy"),
            Capture("viewer-post"),
            Click("Done"),
            Click("Add narration"),
            Recording,
            Capture("voice"),
            Click("This is my voice and I consent to using it in this edition"),
            Capture("consent"),
            Recording,
            Capture("voice-reset"),
            Click("This is my voice and I consent to using it in this edition"),
            #[cfg(feature = "translations")]
            Click("Translate captions"),
            #[cfg(feature = "translations")]
            Click("Draft with agent"),
            #[cfg(feature = "translations")]
            Capture("draft"),
            Click("Export edition"),
            Capture("edition"),
            Click("Close"),
            Click("Save as template"),
            Click("Give it a name"),
            Type("Launch rhythm"),
            Capture("save-template"),
            Click("Save to library"),
            Click("Save series kit"),
            Click("Give it a name"),
            Type("Launch series"),
            Click("Save to library"),
            Click("Brief"),
            Click("My templates"),
            Capture("library"),
            Click("Launch series"),
            Click("Brand kit"),
            Capture("locked"),
            Click("Done"),
            Click("Restore previous brief"),
            Click("My templates"),
            Click("Launch rhythm"),
            Capture("reused"),
            Click("Restore previous brief"),
            Click("Pro"),
            Click("Review"),
            Plus,
            Click("Manage"),
            Click("Disable"),
            Click("Done"),
            Capture("disabled"),
            Click("Open in Video"),
            Capture("needs"),
            Click("Enable Video to edit the timeline"),
            Click("Done"),
            Capture("enabled"),
        ]);
        Self {
            audit: Default::default(),
            dir,
            actions,
            checks: Checks::default(),
            input: VecDeque::new(),
            pending: None,
            settling: 4,
            shots: Default::default(),
            times: vec![],
            integration: vec![],
            was_indexing: false,
            changed: Instant::now(),
            dialog: None,
            dialog_changed: Instant::now(),
            #[cfg(feature = "gpu-tests")]
            connection_rows: vec![],
            done: false,
            minimizing: None,
            minimized: false,
            version_menu: None,
        }
    }
    pub fn defaults(dir: PathBuf, reopen: bool) -> Self {
        use Step::*;
        let mut test = Self::new(dir);
        #[cfg(feature = "gpu-tests")]
        if reopen && std::env::var_os("CUTROOM_NATIVE_TRANSPORT").is_some() {
            test.actions = VecDeque::from([
                Click("Menu"),
                Click("Help"),
                Click("Choose an agent…"),
                Capture("chat-provider"),
                Click("Select"),
                Click("Ask about this cut…"),
                Type("Add Deep focus at 0:04 for 0.5 s"),
                Capture("chat-draft"),
                Click("Send"),
                Capture("chat-approval"),
                Click("Allow once"),
                Capture("chat-edited"),
            ]);
            return test;
        }
        test.actions = if reopen {
            VecDeque::from([
                Capture("reopen"),
                Click("Keep viewing"),
                Click("Review"),
                Capture("playback"),
                Shortcut(Key::O),
                Capture("recent-projects"),
                Click("Reopen"),
                Capture("recent-open"),
                Shortcut(Key::O),
                Click("Clear list"),
                Capture("recent-empty"),
            ])
        } else {
            VecDeque::from([
                Capture("first-run"),
                Click("Done"),
                Click("Menu"),
                Click("Help"),
                Click("Choose an agent…"),
                Capture("first-agent"),
                Click(crate::chat::OFFLINE),
                Capture("offline-choice"),
                Click("Pro"),
                Capture("bundled"),
                Shortcut(Key::Num3),
                Capture("bundled-motion"),
                Shortcut(Key::Comma),
                Click("Violet"),
                Click(if std::env::var_os("CUTROOM_REVIEW_LIGHT").is_some() {
                    "Dark"
                } else {
                    "Light"
                }),
                Click("Left"),
                Click("Hide"),
                Click("Subtitles only"),
                Click("Done"),
                Capture("saved-appearance"),
                Shortcut(Key::Num1),
                Click("Try demo"),
                Capture("demo-ready"),
            ])
        };
        #[cfg(feature = "gpu-tests")]
        if !reopen
            && std::env::var_os("CUTROOM_CHECK_ACP").is_some()
            && std::env::var_os("CUTROOM_DATA_DIR")
                .is_some_and(|dir| Path::new(&dir).starts_with(&test.dir))
        {
            let i = test
                .actions
                .iter()
                .position(|step| matches!(step, Capture("first-agent")))
                .unwrap();
            for (n, step) in [
                CheckAdapter("Codex"),
                Capture("codex-connection"),
                CheckAdapter("Claude Code"),
                Capture("claude-connection"),
            ]
            .into_iter()
            .enumerate()
            {
                test.actions.insert(i + 1 + n, step);
            }
            if std::env::var("CUTROOM_CHECK_ACP").as_deref() == Ok("registry") {
                for (n, step) in [
                    Click("Add agent"),
                    Capture("agent-registry"),
                    Click("Search the ACP Registry"),
                    Type("claude"),
                    Capture("registry-search"),
                    Type("-no-match-123"),
                    Capture("registry-empty"),
                    Click("Hide registry"),
                    Capture("registry-hidden"),
                    Size(980, 660),
                    Click("Add agent"),
                    Capture("registry-compact"),
                    Click("Hide registry"),
                    Size(1300, 820),
                ]
                .into_iter()
                .enumerate()
                {
                    test.actions.insert(i + 5 + n, step);
                }
            }
            if std::env::var("CUTROOM_CHECK_ACP").as_deref() == Ok("install") {
                test.actions.truncate(i + 1);
                for (id, name, registry, package, installed, connected) in [
                    (
                        "codex-acp",
                        "Codex",
                        "agent-registry",
                        "codex-package",
                        "codex-installed",
                        "codex-connection",
                    ),
                    (
                        "claude-acp",
                        "Claude Code",
                        "second-registry",
                        "claude-package",
                        "claude-installed",
                        "claude-connection",
                    ),
                ] {
                    test.actions.extend([
                        Click("Add agent"),
                        Capture(registry),
                        Click("Search the ACP Registry"),
                        Type(id),
                        Capture(package),
                        InstallAdapter(id),
                        Capture(installed),
                        CheckAdapter(name),
                        Capture(connected),
                    ]);
                }
                test.actions.push_back(Shortcut(Key::Escape));
            }
        }
        #[cfg(feature = "gpu-tests")]
        if !reopen
            && std::env::var_os("CUTROOM_CHECK_STORE").is_some()
            && std::env::var_os("CUTROOM_DATA_DIR")
                .is_some_and(|folder| Path::new(&folder).starts_with(&test.dir))
        {
            test.actions = VecDeque::from([
                Click("Done"),
                Click("Pro"),
                Plus,
                Capture("available"),
                Click("Updates"),
                Click("Check for updates"),
                Capture("release-offer"),
                Click("Editors"),
                Click("Update"),
                Capture("progress"),
                Click("Stop download"),
                Capture("cancelled"),
                Click("Update"),
                Capture("updated"),
                Click("Roll back"),
                Capture("rolled-back"),
                Click("Delete"),
                Capture("delete-sound"),
                Click("Confirm uninstall"),
                Capture("removed"),
                Click("Reinstall"),
                Capture("reinstalled"),
                Click("Done"),
            ]);
        }
        // Installer verification uses a throwaway profile underneath the
        // requested test folder. Never install into a regular user profile.
        if !reopen
            && std::env::var_os("CUTROOM_VERIFY_OFFLINE_STORE").is_some()
            && std::env::var_os("CUTROOM_DATA_DIR")
                .is_some_and(|dir| Path::new(&dir).starts_with(&test.dir))
            && project::resources().is_some()
            && module_manager::Repository::configured().is_ok_and(|repo| repo.is_offline())
        {
            test.actions.push_back(Plus);
            test.actions.extend([
                Click("Updates"),
                Click("Check for updates"),
                Capture("offline-updates"),
                Click("Editors"),
            ]);
            for name in [
                "added-photo",
                "added-sound",
                "added-vector",
                "added-animation",
            ] {
                test.actions
                    .extend([Click("Install"), Capture(name), Click("Less")]);
            }
            test.actions.extend([Click("Done"), Capture("all-editors")]);
        }
        test
    }
    pub fn tools(dir: PathBuf) -> Self {
        use Step::*;
        let mut test = Self::new(dir);
        test.actions = VecDeque::from([
            Tool(1),
            Capture("quick-video"),
            Click("V1  ·  0:15"),
            Capture("cut-selection"),
            Shortcut(Key::Escape),
            Click("Mute"),
            Click("Play"),
            Capture("quick-play"),
            Click("Pause"),
            Scrub(43),
            Capture("quick-scrub"),
            Scrub(4),
            Click("Later"),
            Capture("quick-reorder"),
            Click("Export"),
            Capture("edit-guard"),
            Click("Review changes"),
            Capture("quick-returned"),
            Click("Apply changes"),
            Capture("quick-applied"),
            Click("Undo"),
            Capture("quick-undone"),
            Click("Picture"),
            Capture("quick-picture"),
            Click("Trim"),
            Scrub(4),
            Capture("quick-trim"),
            Click("Trim start"),
            Click("Apply changes"),
            Capture("quick-shorter"),
            Click("Undo"),
            Click("Scene"),
            Capture("quick-untrimmed"),
            Scrub(4),
            Click("Try “faster here”"),
            Type("faster here"),
            Click("Apply note"),
            Capture("quick-note"),
            Click("Undo"),
            Capture("quick-note-undone"),
            Tool(2),
            Scrub(4),
            Capture("quick-motion"),
            Click("Lower third"),
            Click("Apply changes"),
            Capture("quick-title"),
            Tool(4),
            Capture("quick-sound"),
            Click("Duck music"),
            Click("Apply changes"),
            Capture("quick-mixed"),
            Click("Check levels"),
            Capture("quick-levels"),
            Tool(3),
            Scrub(31),
            Capture("quick-photo"),
            Click("Save cover"),
            Capture("quick-cover"),
            Scrub(57),
            Click("Saved"),
            Click("Make space for deep work."),
            Type("more "),
            Capture("quick-headline"),
            Click("Save cover"),
            Capture("quick-revised-cover"),
            Click("No. 2"),
            Scrub(62),
            Click("Save cover"),
            Capture("quick-second-cover"),
            Tool(5),
            Capture("quick-vector"),
            Click("Oval"),
            Capture("quick-layer"),
            Click("Full editor"),
            Capture("graphic-guard"),
            Click("Review changes"),
            Click("Save artwork"),
            Capture("quick-svg"),
            Tool(6),
            Capture("quick-animation"),
            Click("End"),
            Capture("quick-end"),
            Click("Save scene"),
            Capture("quick-scene"),
            Size(980, 660),
            Tool(1),
            Capture("small-tools"),
            Shortcut(Key::L),
            Tool(2),
            Capture("light-tools"),
            Tool(0),
            Click("Review"),
            Capture("return-review"),
        ]);
        test
    }
    pub fn single_window(dir: PathBuf) -> Self {
        use Step::*;
        let mut test = Self::new(dir);
        test.audit.enabled = true;
        test.actions = VecDeque::from([
            DockProject,
            StretchProject,
            ReopenClean,
            Capture("checking"),
            Window(0, "studio"),
            Capture("studio"),
            Shortcut(Key::Num2),
            Window(1, "video"),
            Capture("video"),
            ReadTool("Selection"),
            ReadTool("Razor"),
            ReadTool("Selection"),
            #[cfg(target_os = "macos")]
            Shortcut(Key::O),
            #[cfg(target_os = "macos")]
            OwnedSheet,
            Shortcut(Key::Num3),
            Window(2, "motion"),
            Capture("motion"),
            Shortcut(Key::Num4),
            Window(3, "photo"),
            Capture("photo"),
            Shortcut(Key::Num5),
            Window(4, "sound"),
            Capture("sound"),
            Shortcut(Key::Num6),
            Window(5, "vector"),
            Capture("vector"),
            Shortcut(Key::Num7),
            Window(6, "animation"),
            Capture("animation"),
            Shortcut(Key::Num2),
            Window(1, "returned"),
            Capture("returned"),
            Resize,
            Window(1, "resized"),
            Capture("resized"),
            KillVideo,
            Probe(Check::Crashed),
            Capture("restart"),
            Click("Restart"),
            Window(1, "recovered"),
            Capture("recovered"),
        ]);
        // The installed-app audit starts with the complete demo edit, while
        // the ordinary window test opens an unplanned shoot. Capture the
        // production controls without starting an agent or changing the cut.
        if std::env::var_os("CUTROOM_CHECK_FINISHED_EDIT").is_some() {
            let mut first = VecDeque::from([
                Workflow(2),
                Capture("versions"),
                Shortcut(Key::Comma),
                Capture("appearance"),
                Click("Done"),
                Size(980, 660),
                VersionMenu,
                Capture("version-menu"),
                Click("V5    Follow the reference rhythm    ·    0:15"),
                Capture("version-five"),
                VersionMenu,
                Click("V1    Lead with the payoff    ·    0:15"),
                Size(1300, 820),
                Workflow(3),
                Capture("review"),
            ]);
            first.append(&mut test.actions);
            first.extend([
                Size(1300, 820),
                Click("Quick tools"),
                Capture("quick-video"),
            ]);
            test.actions = first;
        }
        test
    }
    pub fn embed(dir: PathBuf) -> Self {
        use Check::*;
        use Step::*;
        let mut test = Self::new(dir);
        test.actions = VecDeque::from([
            Capture("project"),
            Click("Live"),
            Shortcut(Key::Num1),
            Click("Versions"),
            Capture("approved-plan"),
            Click("Approve and preview"),
            Probe(Open),
            Capture("host"),
            Click("Ask about this cut…"),
            Type("Trim the opening picture in Video"),
            Click("Send"),
            Capture("live-approval"),
            Click("Allow once"),
            Capture("live-edited"),
            Move,
            Probe(Moved),
            Resize,
            Probe(Resized),
            Capture("resized"),
            Minimize { shortcut: false },
            Minimize { shortcut: true },
            Capture("unminimized"),
            Shortcut(Key::Num1),
            Probe(Hidden),
            Click("Drop"),
            Capture("studio-return"),
            Shortcut(Key::Num2),
            Probe(Restored),
            Probe(Crash),
            Probe(Crashed),
            Capture("restart"),
            Click("Restart"),
            Probe(Recovered),
            Capture("recovered"),
            Click("Timeline"),
            Capture("documents"),
            Click("Keep editing"),
            Click("Find a take"),
            Type("morning"),
            Capture("transcript"),
            Shortcut(Key::Num2),
            Click("Quick tools"),
            Capture("quick-return"),
            Plus,
            Click("Performance"),
            Click("After 10 sec"),
            Capture("running-session"),
            Click("Done"),
            Capture("unsaved-retained"),
            Drop,
            Capture("switch-guard"),
            Click("Stay here"),
            QuitRequest,
            Capture("quit-guard"),
            Click("Stay here"),
            QuitRequest,
            Click("Save or discard…"),
            Probe(CancelSave),
            Click("Quick tools"),
            Click("Revert"),
            Capture("close-session"),
            Click("Discard changes"),
            Capture("released"),
            Click("Full editor"),
            SavedEditor,
            Capture("saved-session"),
            Tool(0),
            Retired,
            Tool(1),
            Capture("quick-after-idle"),
        ]);
        test
    }
    pub fn input(&mut self, raw: &mut RawInput) {
        // Keep native window, focus and viewport events. Only scripted
        // gestures should edit these disposable test documents.
        raw.events
            .retain(|event| matches!(event, Event::WindowFocused(_)));
        raw.dropped_files.clear();
        raw.hovered_files.clear();
        match self.input.pop_front() {
            Some(Input::Project(path)) => raw.dropped_files.push(Arc::new(DropPath(path))),
            Some(Input::QuitRequest) => raw
                .viewports
                .entry(raw.viewport_id)
                .or_default()
                .events
                .push(egui::ViewportEvent::Close),
            Some(Input::Text(text)) => raw.events.push(Event::Text(text.into())),
            Some(Input::Point(pos)) => raw.events.push(Event::PointerMoved(pos)),
            Some(Input::Pointer(pos, pressed)) => {
                raw.events.push(Event::PointerMoved(pos));
                raw.events.push(Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                });
            }
            Some(Input::NewLine(pressed)) => {
                raw.events.push(Event::ModifiersChanged(if pressed {
                    Modifiers::SHIFT
                } else {
                    Modifiers::NONE
                }));
                raw.events.push(Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::SHIFT,
                });
            }
            Some(Input::Key(key, pressed)) => {
                let command = !matches!(
                    key,
                    Key::Escape | Key::V | Key::ArrowRight | Key::Enter | Key::Backspace
                );
                if pressed && command && self.audit.enabled && key != Key::O {
                    self.audit.started = Some(Instant::now());
                }
                let modifiers = Modifiers {
                    command,
                    ctrl: command && !cfg!(target_os = "macos"),
                    mac_cmd: command && cfg!(target_os = "macos"),
                    shift: matches!(key, Key::L | Key::A),
                    ..Default::default()
                };
                raw.events.push(Event::ModifiersChanged(if pressed {
                    modifiers
                } else {
                    Modifiers::default()
                }));
                raw.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                });
            }
            Some(Input::Drop) => {
                let path = std::env::current_dir()
                    .unwrap()
                    .join("fixtures/launch-demo");
                raw.dropped_files.push(Arc::new(DropPath(path)));
            }
            Some(Input::Recording) => raw
                .dropped_files
                .push(Arc::new(DropPath(self.dir.join("synthetic-test.wav")))),
            None => (),
        }
    }
    fn finish(&mut self, ctx: &Context, studio: &Studio, failure: Option<String>) {
        self.done = true;
        let summary = json!({"error":failure,"project":studio.project.as_ref().map(|p|&p.root),"agent":studio.agent,
            "index_frames_ms":self.times,"integration_cpu_ms":self.integration,
            "first_frame_ms":studio.first_frame,"minimized":self.minimized,"shots":self.shots,"embedding":self.checks.results,
            "pane_checks":self.audit.input,"owned_sheet":self.audit.owned_sheet,
            "before_reopen":self.audit.before_reopen,"before_ports":self.audit.before_ports});
        if let Err(e) = project::save_json(&self.dir.join("smoke.json"), &summary) {
            eprintln!("Cannot write smoke report: {e}");
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    pub fn tick(
        &mut self,
        ui: &Ui,
        studio: &Studio,
        indexing: bool,
        duration: Duration,
        frame: &eframe::Frame,
    ) {
        if self.done {
            return;
        }
        self.audit.presented(studio, ui.ctx());
        if self.dialog != studio.dialog {
            self.dialog = studio.dialog;
            self.dialog_changed = Instant::now();
        }
        if indexing {
            self.times.push(duration.as_secs_f64() * 1000.);
        }
        if self.was_indexing
            && let Some(cpu) = frame.info().cpu_usage
        {
            self.integration.push(cpu as f64 * 1000.);
        }
        self.was_indexing = indexing;
        if let Some(error) = &studio.error {
            self.finish(ui.ctx(), studio, Some(error.clone()));
            return;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(true) => self.pending = None,
                Err(mpsc::TryRecvError::Empty)
                    if self.changed.elapsed() < Duration::from_secs(20) =>
                {
                    return;
                }
                _ => return self.finish(ui.ctx(), studio, Some("Window capture failed".into())),
            }
        }
        let during = match self.actions.front() {
            Some(Step::Capture("indexing")) => Some(crate::app::Busy::Index),
            Some(Step::Capture("rendering")) => Some(crate::app::Busy::Render),
            Some(Step::Capture("exporting")) => Some(crate::app::Busy::Export),
            #[cfg(feature = "gpu-tests")]
            Some(Step::Capture("progress") | Step::Click("Stop download")) => {
                Some(crate::app::Busy::Install)
            }
            Some(
                Step::Capture(
                    "chat-approval" | "chat-second" | "chat-undo" | "chat-pending"
                    | "live-approval",
                )
                | Step::Click("Allow once" | "Decline" | "Stop"),
            ) => Some(crate::app::Busy::Chat),
            _ => None,
        };
        if during == Some(crate::app::Busy::Chat) && studio.approval.is_none() {
            if self.changed.elapsed() > Duration::from_secs(15) {
                return self.finish(
                    ui.ctx(),
                    studio,
                    Some("The proposed change did not request approval.".into()),
                );
            }
            return;
        }
        let checking = matches!(self.actions.front(), Some(Step::Capture("checking")));
        if checking && self.input.is_empty() {
            if studio.dialog != Some(crate::app::Dialog::Checking) {
                return self.finish(
                    ui.ctx(),
                    studio,
                    Some("Missed the document check on clean reopen".into()),
                );
            }
            if !labels(ui)
                .iter()
                .any(|(label, _)| label == "Checking documents")
            {
                return;
            }
            self.settling = 0;
        }
        if !self.input.is_empty()
            || (studio.busy.is_some() && studio.busy != during)
            || (!checking && studio.dialog == Some(crate::app::Dialog::Checking))
            || studio.store.updates.busy()
            || !studio.store.ready
        {
            return;
        }
        if self.settling > 0 {
            self.settling -= 1;
            return;
        }
        let Some(&next) = self.actions.front() else {
            self.finish(ui.ctx(), studio, None);
            return;
        };
        if self.changed.elapsed() > Duration::from_secs(180) {
            return self.finish(ui.ctx(), studio, Some(format!("Timed out before {next:?}")));
        }
        match next {
            Step::DockProject | Step::StretchProject => {
                let Some((_, label)) = labels(ui).into_iter().find(|(title, _)| title == "Project")
                else {
                    return self.finish(ui.ctx(), studio, Some("Project tab unavailable".into()));
                };
                let (a, b) = if matches!(next, Step::DockProject) {
                    (label.center(), egui::pos2(28., 220.))
                } else {
                    let Some(group) = studio.dock().group(crate::panels::Edge::Left) else {
                        return self.finish(
                            ui.ctx(),
                            studio,
                            Some("Project tab did not dock at the left".into()),
                        );
                    };
                    (
                        egui::pos2(f32::from(group.width), 250.),
                        egui::pos2(318., 250.),
                    )
                };
                self.input.push_back(Input::Point(a));
                self.input.push_back(Input::Pointer(a, true));
                for i in 1..=6 {
                    self.input
                        .push_back(Input::Point(a + (b - a) * (i as f32 / 6.)));
                }
                self.input.push_back(Input::Pointer(b, false));
            }
            Step::ReopenClean => {
                if self.changed.elapsed() > Duration::from_secs(60) {
                    return self.finish(
                        ui.ctx(),
                        studio,
                        Some("The six clean editors did not warm.".into()),
                    );
                }
                let Some(editors) = (1..=craft_adapter::APPS.len())
                    .map(|n| {
                        let editor = studio.editors.tabs.get(&n)?;
                        let state = editor.status();
                        (state.phase == craft_host::Phase::Ready && editor.has_frame())
                            .then_some((state.pid?, state.endpoint?.port))
                    })
                    .collect::<Option<Vec<_>>>()
                else {
                    return;
                };
                let Some(project) = &studio.project else {
                    return;
                };
                (self.audit.before_reopen, self.audit.before_ports) = editors.into_iter().unzip();
                eprintln!("Reopening the clean test project with all six editors warm.");
                self.input.push_back(Input::Project(project.root.clone()));
            }
            #[cfg(target_os = "macos")]
            Step::OwnedSheet => {
                if self.changed.elapsed() > Duration::from_secs(12) {
                    return self.finish(
                        ui.ctx(),
                        studio,
                        Some("Video did not open an owned sheet or return from it.".into()),
                    );
                }
                match self.audit.cancel_file_sheet(frame) {
                    Ok(true)
                        if !studio.sheets.active()
                            && studio
                                .editors
                                .tabs
                                .get(&1)
                                .is_some_and(|e| !e.checking_files()) => {}
                    Ok(_) => return,
                    Err(e) => {
                        return self.finish(ui.ctx(), studio, Some(format!("File sheet: {e}")));
                    }
                }
            }
            Step::Window(tab, name) => {
                match self
                    .audit
                    .sample(&self.dir, studio, tab, name, self.changed.elapsed())
                {
                    Ok(true) => (),
                    Ok(false) => return,
                    Err(e) => return self.finish(ui.ctx(), studio, Some(format!("Window: {e:#}"))),
                }
            }
            Step::ReadTool(tool) => match self.audit.probe(studio, tool, self.changed.elapsed()) {
                Ok(None) => return,
                Ok(Some(Some(pos))) => {
                    for down in [true, false] {
                        self.input.push_back(Input::Pointer(pos, down));
                    }
                }
                Ok(Some(None)) if tool == "Razor" => {
                    for down in [true, false] {
                        self.input.push_back(Input::Key(Key::V, down));
                    }
                }
                Ok(Some(None)) => (),
                Err(e) => return self.finish(ui.ctx(), studio, Some(format!("Input: {e:#}"))),
            },
            Step::KillVideo => {
                if let Err(e) = studio.editors.tabs[&1].crash_check() {
                    return self.finish(ui.ctx(), studio, Some(format!("Crash: {e}")));
                }
            }
            Step::SavedEditor => {
                let Some(video) = studio.editors.tabs.get(&1) else {
                    return self.finish(ui.ctx(), studio, Some("Missing saved editor.".into()));
                };
                let state = video.status();
                if !matches!(
                    state.phase,
                    craft_host::Phase::Ready | craft_host::Phase::Starting
                ) || video.launch.document.is_none()
                    || self.changed.elapsed().as_secs() > 45
                {
                    return self.finish(
                        ui.ctx(),
                        studio,
                        Some("Could not open the saved timeline.".into()),
                    );
                }
                if state.phase != craft_host::Phase::Ready
                    || state.saved != Some(true)
                    || !state
                        .window
                        .is_some_and(|window| video.pane().matches(&window))
                {
                    return;
                }
                eprintln!("The reopened Video timeline reports no unsaved changes.");
            }
            Step::Retired => {
                if self.changed.elapsed().as_secs() > 35 {
                    return self.finish(
                        ui.ctx(),
                        studio,
                        Some("The saved editor did not retire.".into()),
                    );
                }
                if !studio.editors.tabs.is_empty() {
                    return;
                }
                if self.changed.elapsed() < Duration::from_secs(9) {
                    return self.finish(
                        ui.ctx(),
                        studio,
                        Some("The saved editor closed too early.".into()),
                    );
                }
            }
            Step::Probe(step) => {
                match self
                    .checks
                    .tick(step, &self.dir, studio, self.changed.elapsed())
                {
                    Ok(false) => return,
                    Err(e) => {
                        return self.finish(
                            ui.ctx(),
                            studio,
                            Some(format!("{step:?} check: {e:#}")),
                        );
                    }
                    Ok(true) => eprintln!("Video check {step:?} passed."),
                }
            }
            Step::Minimize { shortcut } => {
                if let Some(rx) = &self.minimizing {
                    match rx.try_recv() {
                        Ok(true) => {
                            self.minimizing = None;
                            self.minimized = true;
                        }
                        Err(mpsc::TryRecvError::Empty) => return,
                        _ => {
                            return self.finish(
                                ui.ctx(),
                                studio,
                                Some("The editor remained visible while minimized.".into()),
                            );
                        }
                    }
                } else if !self.minimized {
                    let Some(host) = frame.winit_window().cloned() else {
                        return;
                    };
                    let window = studio.editors.tabs[&1].window_monitor();
                    let (tx, rx) = mpsc::channel();
                    self.minimizing = Some(rx);
                    let ctx = ui.ctx().clone();
                    if shortcut {
                        for pressed in [true, false] {
                            self.input.push_back(Input::Key(Key::M, pressed));
                        }
                    }
                    std::thread::spawn(move || {
                        if !shortcut {
                            host.set_minimized(true);
                        }
                        let start = Instant::now();
                        let hidden = loop {
                            if host.is_minimized() == Some(true)
                                && window().is_some_and(|w| w.visible == Some(false))
                            {
                                break true;
                            }
                            if start.elapsed() > Duration::from_secs(6) {
                                break false;
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        };
                        host.set_minimized(false);
                        let _ = tx.send(hidden);
                        ctx.request_repaint();
                    });
                    return;
                }
                if !self.minimized
                    || studio.editors.minimized
                    || !studio.editors.tabs.get(&1).is_some_and(|e| {
                        e.pane().visible && e.status().window.is_some_and(|w| e.pane().matches(&w))
                    })
                {
                    if self.changed.elapsed() > Duration::from_secs(12) {
                        return self.finish(
                            ui.ctx(),
                            studio,
                            Some("The editor did not minimize and return with the shell.".into()),
                        );
                    }
                    return;
                }
                eprintln!("Video minimized and restored with the shell (shortcut: {shortcut}).");
                // Run both the native title-bar action and the keyboard route.
                self.minimized = shortcut;
            }
            Step::Size(w, h) => {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                        w as f32, h as f32,
                    )))
            }
            Step::Resize => ui
                .ctx()
                .send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(1130., 744.))),
            Step::Move => {
                let pos = ui
                    .ctx()
                    .input(|i| i.viewport().outer_rect.map_or(egui::Pos2::ZERO, |r| r.min));
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::OuterPosition(
                        pos + egui::vec2(30., 17.),
                    ));
            }
            Step::Power(app) => {
                let Some(response) = ui.ctx().read_response(crate::modules::power_id(app)) else {
                    return self.finish(ui.ctx(), studio, Some(format!("Missing {app:?} switch")));
                };
                for pressed in [true, false] {
                    self.input
                        .push_back(Input::Pointer(response.rect.center(), pressed));
                }
            }
            Step::Plus => {
                let Some(rect) = studio.store.plus else {
                    return self.finish(ui.ctx(), studio, Some("Missing module button".into()));
                };
                for pressed in [true, false] {
                    self.input.push_back(Input::Pointer(rect.center(), pressed));
                }
            }
            Step::VersionMenu => {
                let Some(rect) = self.version_menu else {
                    return self.finish(ui.ctx(), studio, Some("Missing version menu".into()));
                };
                for pressed in [true, false] {
                    self.input.push_back(Input::Pointer(rect.center(), pressed));
                }
            }
            Step::Type(text) => self.input.push_back(Input::Text(text)),
            Step::Tool(n) => {
                let Some((_, r)) = studio
                    .toolbar
                    .as_ref()
                    .and_then(|bar| bar.tools.iter().find(|(id, _)| *id == n))
                else {
                    return self.finish(ui.ctx(), studio, Some(format!("Missing tool {n}")));
                };
                for pressed in [true, false] {
                    self.input.push_back(Input::Pointer(r.center(), pressed));
                }
            }
            Step::Scrub(percent) => {
                let Some(r) = studio
                    .exports
                    .as_ref()
                    .map_or(studio.workspace.ruler, |v| v.ruler)
                else {
                    return self.finish(ui.ctx(), studio, Some("No timeline.".into()));
                };
                let pos = r.lerp_inside(egui::vec2(percent as f32 / 100., 0.5));
                for pressed in [true, false] {
                    self.input.push_back(Input::Pointer(pos, pressed));
                }
            }
            #[cfg(feature = "gpu-tests")]
            Step::InstallAdapter(id) => {
                let buttons: Vec<_> = labels(ui)
                    .into_iter()
                    .filter(|(name, _)| name == "Install")
                    .collect();
                if !studio.setup.only_package(id) || buttons.len() != 1 {
                    return self.finish(
                        ui.ctx(),
                        studio,
                        Some(format!("Expected one matching package for {id}.")),
                    );
                }
                for pressed in [true, false] {
                    self.input
                        .push_back(Input::Pointer(buttons[0].1.center(), pressed));
                }
            }
            #[cfg(feature = "gpu-tests")]
            Step::CheckAdapter(name) => {
                let painted = labels(ui);
                let button = painted.iter().find(|(label, rect)| {
                    label == "Check connection"
                        && painted.iter().any(|(provider, other)| {
                            provider == name && (other.center().y - rect.center().y).abs() < 8.
                        })
                });
                let Some((_, bounds)) = button else {
                    return self.finish(
                        ui.ctx(),
                        studio,
                        Some(format!("Missing connection check for {name}")),
                    );
                };
                for pressed in [true, false] {
                    self.input
                        .push_back(Input::Pointer(bounds.center(), pressed));
                }
            }
            Step::Click(name) => {
                // This diagnostic must never select a real account or accept
                // a proposal outside xtask's freshly imported demo project.
                #[cfg(feature = "gpu-tests")]
                if matches!(name, "Select" | "Send" | "Allow once")
                    && let Ok(provider) = std::env::var("CUTROOM_NATIVE_TRANSPORT")
                {
                    let isolated = matches!(provider.as_str(), "codex" | "claude")
                        && studio.agent == format!("{provider}-local-fixture")
                        && studio.project.as_ref().is_some_and(|p| {
                            p.root == self.dir.join("launch-demo.cutroom")
                                && p.settings.agent == studio.agent
                        })
                        && std::env::var_os("CUTROOM_DATA_DIR")
                            .is_some_and(|p| Path::new(&p).parent() == Some(&self.dir))
                        && (name != "Allow once"
                            || studio.approval.as_ref().is_some_and(|(text, _)| {
                                text.contains("Update V1")
                                    && text.contains("Deep focus")
                                    && text.contains("4.00–4.50 s")
                            }));
                    if !isolated {
                        return self.finish(
                            ui.ctx(),
                            studio,
                            Some("Unexpected chat fixture, provider or proposal.".into()),
                        );
                    }
                }
                let Some((_, bounds)) = labels(ui).into_iter().find(|(text, _)| text == name)
                else {
                    return self.finish(ui.ctx(), studio, Some(format!("Missing button {name}")));
                };
                for pressed in [true, false] {
                    self.input
                        .push_back(Input::Pointer(bounds.center(), pressed));
                }
            }
            Step::Workflow(index) => {
                let Some(r) = studio
                    .workflow
                    .as_ref()
                    .and_then(|row| row.steps.get(index))
                else {
                    return self.finish(ui.ctx(), studio, Some(format!("Missing step {index}")));
                };
                for pressed in [true, false] {
                    self.input.push_back(Input::Pointer(r.center(), pressed));
                }
            }
            Step::NewLine => {
                self.input.push_back(Input::NewLine(true));
                self.input.push_back(Input::NewLine(false));
            }
            Step::Shortcut(key) => {
                if key == Key::Num2 {
                    self.checks.switch = Some(Instant::now());
                }
                for pressed in [true, false] {
                    self.input.push_back(Input::Key(key, pressed));
                }
            }
            Step::QuitRequest => self.input.push_back(Input::QuitRequest),
            Step::Drop => self.input.push_back(Input::Drop),
            Step::Recording => self.input.push_back(Input::Recording),
            Step::Capture(name) => {
                #[cfg(feature = "gpu-tests")]
                if matches!(
                    name,
                    "agent-registry" | "registry-compact" | "second-registry"
                ) && studio.setup.loading
                {
                    self.settling = 3;
                    return;
                }
                #[cfg(feature = "gpu-tests")]
                if name == "progress"
                    && !labels(ui)
                        .iter()
                        .any(|(text, _)| text.contains(" of ") && text.ends_with('%'))
                {
                    if self.changed.elapsed() > Duration::from_secs(20) {
                        return self.finish(
                            ui.ctx(),
                            studio,
                            Some("No download progress was shown.".into()),
                        );
                    }
                    return;
                }
                #[cfg(feature = "gpu-tests")]
                if matches!(name, "codex-connection" | "claude-connection") {
                    let id = if name == "codex-connection" {
                        "codex"
                    } else {
                        "claude"
                    };
                    let rows = labels(ui)
                        .into_iter()
                        .filter(|(text, _)| text.starts_with("ACP v"))
                        .collect::<Vec<_>>();
                    if !matches!(
                        studio.agent_checks.get(id),
                        Some(crate::chat::AdapterStatus::Connected(_))
                    ) || rows.len() != if id == "codex" { 1 } else { 2 }
                    {
                        if self.changed.elapsed() > Duration::from_secs(25) {
                            return self.finish(
                                ui.ctx(),
                                studio,
                                Some(format!("The {id} ACP adapter did not connect.")),
                            );
                        }
                        return;
                    }
                    // A result may add a login row and re-center the modal
                    // after this frame. Match the eventual GPU readback to
                    // stable, painted text bounds before checking contrast.
                    if self.connection_rows != rows {
                        self.connection_rows = rows;
                        self.settling = 3;
                        return;
                    }
                }
                if name == "unsaved-retained" && self.changed.elapsed() < Duration::from_secs(14) {
                    return;
                }
                // A high refresh rate can fit several repaints inside egui's
                // fade-in. Wait for the actual painted window to settle.
                // Asynchronous document checks can replace a progress dialog
                // long after the initiating click. Wait for the resulting
                // dialog too, without resetting the operation timeout.
                let last_transition = self.changed.max(self.dialog_changed);
                if !checking
                    && last_transition.elapsed().as_secs_f32() < ui.style().animation_time + 0.08
                {
                    return;
                }
                if name == "hook-preview"
                    && (studio.creative.preview.is_none()
                        || studio.creative.player.time < 0.5
                        || studio.creative.player.frames[0].is_none())
                {
                    return;
                }
                if name == "playing" && studio.player.time < 1.25 {
                    return;
                }
                if name.starts_with("viewer-")
                    && studio.exports.as_ref().is_none_or(|v| {
                        v.player.frames[0].is_none()
                            || name == "viewer-playing" && v.player.time < 1.25
                    })
                {
                    return;
                }
                if name == "quick-play" && studio.player.time < 1.25 {
                    return;
                }
                if name.starts_with("quick-")
                    && (1..=4).contains(&studio.persona)
                    && studio.player.frames[0].is_none()
                {
                    return;
                }
                if name == "transcript" && studio.matches.is_empty() {
                    return;
                }
                if matches!(
                    name,
                    "review"
                        | "playback"
                        | "commented"
                        | "undo"
                        | "redo"
                        | "mixed"
                        | "restored"
                        | "playing"
                        | "paused"
                ) && studio.player.frames.iter().any(Option::is_none)
                {
                    return;
                }
                let labels = labels(ui)
                    .into_iter()
                    .map(|(text, r)| json!({"text":text,"rect":[r.min.x,r.min.y,r.max.x,r.max.y]}))
                    .collect::<Vec<_>>();
                let coords = |r: Rect| [r.min.x, r.min.y, r.max.x, r.max.y];
                let toolbar = studio.toolbar.as_ref().map(|rail|json!({
                    "rect":coords(rail.bounds),"plus":coords(rail.plus),
                    "tools":rail.tools.iter().map(|&(n,r)| json!({"index":n,"rect":coords(r)})).collect::<Vec<_>>()
                }));
                let flow = studio.workflow.as_ref().map(|flow| {
                    json!({
                        "rect":coords(flow.bounds), "steps":flow.steps.map(coords),
                        "stages":flow.stages.map(|state|format!("{state:?}"))
                    })
                });
                let workspace = json!({
                    "clip":studio.workspace.source.and_then(|i|studio.lib.media.get(i)).map(media_brain::Media::name),
                    "bin":studio.filter,"clean":studio.clean,
                    "native":raw_window_handle::HasWindowHandle::window_handle(frame).is_ok(),
                    "task":studio.busy.map(|task|format!("{task:?}")),
                    "agent_selection":studio.agent,
                    "agent_confirmed":studio.agent_ready(),
                    "first_adapter":studio.agents.iter().find(|agent|agent.adapter.is_some()).map(|agent|&agent.id),
                    "chat_active":studio.chat.has_chat(),
                    "chat_stopped":studio.manager.stop.cancelled(),
                    "chat_approval":studio.approval.as_ref().map(|(text,_)|text),
                    "chat_graphics":studio.plans.get(1).and_then(|p|p.beats.first()).map(|b|&b.motion_graphics),
                    "modal":studio.dialog.map(|dialog|format!("{dialog:?}")),
                    "pane_pixels":studio.editors.compositor.presented(studio.persona)
                        .map(|r|crate::single_window::pixels(r,ui.ctx().pixels_per_point())),
                    "requested":studio.brief.versions, "selection":studio.selected,
                    "dirty_board":studio.board_changes.pending().is_some(),
                    "viewer":studio.exports.as_ref().map(|v| json!({
                        "screen":v.screen.map(coords), "time":v.player.time,
                        "playing":v.player.playing, "muted":v.player.muted
                    })),
                    "speech":studio.preferences.speech,
                    "sessions":studio.preferences.sessions,
                    "project_speech":studio.brain.as_ref().map(|b|b.speech),
                    "editor_processes":studio.editors.tabs.len(),"full":studio.full_editor(),
                    "ruler":studio.workspace.ruler.map(coords),
                    "changed":studio.workspace.has_draft(studio.selected),
                    "pending":studio.workspace.pending().is_some(),
                    "catalog_revision":studio.store.updates.verified.as_ref().map(|r|r.revision),
                    "seconds":studio.plans.first().map(planner::EditPlan::duration),
                    "first_role":studio.plans.first().and_then(|p| p.beats.first()).map(|b| b.role),
                    "duck":studio.plans.first().and_then(|p|p.music.as_ref()).map(|m|m.duck_db),
                });
                let mut shot = json!({
                    "workflow":flow, "panel":studio.side,
                    "toolbar":toolbar, "accent":studio.t.choice, "reduced_motion":studio.t.reduced_motion, "panels":studio.dock(),
                    "edition":studio.narration.finished,
                    "voice_consent":studio.narration.request.recording.as_ref().is_some_and(|r|r.consent),
                    "can_render_voice":studio.plans.get(studio.selected).is_some_and(|plan|studio.narration.request.validate(plan).is_ok()),
                    "suggested":studio.creative.use_suggestion,"hooks":studio.creative.hooks.len(),
                    "hook_preview":studio.creative.preview.is_some(),"covers":studio.covers.len(),
                    "hook_playhead":studio.creative.player.time, "hook_playing":studio.creative.player.playing,
                    "draft":studio.revised_brief(), "can_export":studio.can_step(4),
                    "template":studio.brief.template.as_ref().map(|t| &t.name),
                    "series":studio.brief.series.as_ref().map(|s| &s.name),
                    "playhead":studio.player.time, "playing":studio.player.playing, "muted":studio.player.muted,
                    "progressive":studio.ready, "notes": studio.review.comments,
                    "edits": studio.review.revisions.first().map(|r|r.changes.len()),
                    "taste":[studio.taste.picks,studio.taste.rejections,studio.taste.comments],
                    "strategy":studio.plans.first().map(|p|p.strategy),
                    "labels":labels,"available":studio.available,"tab":studio.persona,"pro":studio.pro,"step":studio.step,"light":studio.t.light,
                    "media":studio.lib.media.len(),"missing":studio.lib.missing().map(|l|l.number).collect::<Vec<_>>(),
                    "plans":studio.plans.len(),"approved":studio.approved,"exported":studio.report.is_some(),
                    "scale":ui.ctx().pixels_per_point()
                });
                if let (Value::Object(main), Value::Object(extra)) = (&mut shot, workspace) {
                    main.extend(extra);
                }
                #[cfg(feature = "gpu-tests")]
                if std::env::var_os("CUTROOM_NATIVE_TRANSPORT").is_some() {
                    shot["chat_tools"] = json!(studio.chat.tool_states());
                }
                #[cfg(feature = "gpu-tests")]
                if std::env::var_os("CUTROOM_CHECK_STORE").is_some() {
                    shot["inventory"] = Value::Object(
                        studio
                            .store
                            .rows
                            .iter()
                            .map(|row| {
                                (
                                    row.app.id().to_string(),
                                    json!({
                                        "version":row.version, "enabled":row.enabled,
                                        "previous":row.previous, "managed_bytes":row.managed_bytes
                                    }),
                                )
                            })
                            .collect(),
                    );
                }
                self.shots.insert(name.into(), shot);
                eprintln!("Capturing {name}");
                let path = self.dir.join(format!("{name}.png"));
                let (tx, rx) = mpsc::channel();
                self.pending = Some(rx);
                let ctx = ui.ctx().clone();
                ui.ctx().request_screenshot(move |image| {
                    std::thread::spawn(move || {
                        let data: Vec<u8> =
                            image.pixels.iter().flat_map(|c| c.to_array()).collect();
                        let result = image::save_buffer(
                            path,
                            &data,
                            image.width() as u32,
                            image.height() as u32,
                            image::ColorType::Rgba8,
                        );
                        let _ = tx.send(result.is_ok());
                        ctx.request_repaint();
                    });
                });
            }
        }
        self.changed = Instant::now();
        self.actions.pop_front();
        self.settling = if studio.editors.check && matches!(next, Step::Shortcut(_)) {
            0
        } else {
            3
        };
    }
}

/// Read painted text, including hand-drawn button labels. Ignore clipped labels.
fn labels(ui: &Ui) -> Vec<(String, Rect)> {
    fn visit(shape: &Shape, clip: Rect, result: &mut Vec<(String, Rect)>) {
        match shape {
            Shape::Text(text) => {
                let rect = text.visual_bounding_rect().intersect(clip);
                if rect.is_positive() && text.fallback_color.a() > 0 {
                    result.push((text.galley.text().to_owned(), rect));
                }
            }
            Shape::Vec(group) => {
                for shape in group {
                    visit(shape, clip, result)
                }
            }
            _ => (),
        }
    }
    let mut ids = ui.ctx().memory(|m| m.layer_ids().collect::<Vec<_>>());
    if !ids.contains(&ui.layer_id()) {
        ids.push(ui.layer_id());
    }
    let screen = ui.ctx().content_rect();
    let mut results = vec![];
    ui.ctx().graphics(|g| {
        for id in ids {
            if let Some(list) = g.get(id) {
                for entry in list.all_entries() {
                    visit(
                        &entry.shape,
                        entry.clip_rect.intersect(screen),
                        &mut results,
                    );
                }
            }
        }
    });
    results
}
