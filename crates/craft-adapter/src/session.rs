use crate::{APPS, App, Control, Intent, Mcp};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, sync::LazyLock};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Map {
    engine: BTreeMap<String, String>,
    tools: BTreeMap<String, String>,
    control: BTreeMap<String, String>,
}
static MAPS: LazyLock<[Map; 6]> = LazyLock::new(|| {
    [
        include_str!("../maps/filmcraft.toml"),
        include_str!("../maps/effectcraft.toml"),
        include_str!("../maps/photocraft.toml"),
        include_str!("../maps/soundcraft.toml"),
        include_str!("../maps/vectorcraft.toml"),
        include_str!("../maps/anicraft.toml"),
    ]
    .map(|source| toml::from_str(source).expect("invalid adapter map"))
});

impl App {
    pub(crate) fn needs_editor_check(self) -> bool {
        matches!(self, Self::Motion | Self::Sound)
    }

    // These two control servers have no launch nonce. Both answer ui.inspect,
    // so check the pinned response shape before trusting this connection.
    // A blank composition and a machine with no audio device are both valid.
    fn matches_editor(self, state: &Value) -> bool {
        let size = |key: &str| {
            state[key]
                .as_array()
                .is_some_and(|xy| xy.len() == 2 && xy.iter().all(Value::is_number))
        };
        state["playing"].is_boolean()
            && match self {
                Self::Motion => {
                    size("window")
                        && state.get("window_size").is_none()
                        && state
                            .get("activeComp")
                            .is_some_and(|id| id.is_null() || id.is_u64())
                        && state["selectedLayers"].is_array()
                        && state["time"].is_number()
                }
                Self::Sound => {
                    size("window_size")
                        && state.get("activeComp").is_none()
                        && state["position"].is_number()
                        && state
                            .get("audio_device")
                            .is_some_and(|device| device.is_null() || device.is_string())
                }
                _ => false,
            }
    }

    fn map(self) -> &'static Map {
        &MAPS[APPS.iter().position(|&app| app == self).unwrap()]
    }
    pub fn intents(self, gui: bool) -> Vec<&'static str> {
        let m = self.map();
        let mut names: Vec<_> = m
            .engine
            .keys()
            .chain(m.tools.keys())
            .map(String::as_str)
            .collect();
        if gui {
            names.extend(m.control.keys().map(String::as_str))
        }
        names
    }
    pub fn catalog(self) -> Result<Vec<CommandEntry>> {
        let _lease = self.lease()?;
        let mut command = project::worker_command(self.cli());
        command.arg("commands");
        if self != App::Animation {
            command.arg("--json");
        }
        let output = command.output()?;
        ensure!(
            output.status.success(),
            "Could not read the module catalog. Check the CLI installation."
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    }
    /// The installer owns the exclusive module lease and needs to test
    /// the newly linked executable before enabling normal launches.
    pub fn health_check(self, cli: &Path, root: &Path) -> Result<usize> {
        let mcp = Mcp::probe(self, cli, &root.canonicalize()?)?;
        let mut session = Session {
            app: self,
            backend: Backend::Stdio(mcp),
        };
        let start = std::time::Instant::now();
        let response = session.execute_with(Intent::Commands, &mut |_| {
            ensure!(
                start.elapsed() < std::time::Duration::from_secs(15),
                "Module health check timed out."
            );
            Ok(())
        })?;
        let payload = response.to_string();
        let known = self
            .map()
            .engine
            .values()
            .filter(|id| payload.contains(id.as_str()))
            .count();
        ensure!(
            known > 0 && known == self.map().engine.len(),
            "No compatible editor commands were returned."
        );
        Ok(known)
    }
    pub fn check_catalog(self) -> Result<()> {
        let catalog = self.catalog()?;
        for name in self.map().engine.values() {
            ensure!(
                catalog.iter().any(|entry| &entry.id == name),
                "{self:?} is missing {name}"
            );
        }
        Ok(())
    }
}
#[derive(Deserialize, Debug)]
pub struct CommandEntry {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub params: Value,
}

pub struct Session {
    app: App,
    backend: Backend,
}
enum Backend {
    Stdio(Mcp),
    Live {
        control: Control,
        check_editor: bool,
    },
}
impl Session {
    pub fn headless(app: App, root: &Path) -> Result<Self> {
        Ok(Self {
            app,
            backend: Backend::Stdio(Mcp::headless(app, root)?),
        })
    }
    pub fn live(control: Control) -> Self {
        Self {
            app: control.app(),
            backend: Backend::Live {
                check_editor: control.app().needs_editor_check(),
                control,
            },
        }
    }
    pub fn bridge(endpoint: &crate::Endpoint, root: &Path) -> Result<Self> {
        Ok(Self {
            app: endpoint.app,
            backend: Backend::Stdio(Mcp::bridge(endpoint, root)?),
        })
    }
    pub fn execute(&mut self, intent: Intent<'_>) -> Result<Value> {
        self.execute_with(intent, &mut |_| Ok(()))
    }
    /// A hidden editor can be retired only when its public API confirms that
    /// every open document is clean. A missing field or failed read keeps it
    /// warm. In particular, Photo can have several documents and its active
    /// document alone cannot answer this question.
    pub fn can_suspend(&mut self, ui: &Value) -> bool {
        if !ui.is_object()
            || !ui["dialog"].is_null()
            || ui["dialogs"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
            || ui["playing"] == true
            || ui["playback"]["playing"] == true
            || ui["sourcePlayback"]["playing"] == true
        {
            return false;
        }
        self.saved(ui) == Some(true)
    }
    /// An authoritative answer for *all* open documents. Unknown is different
    /// from dirty. Photo and Animation negotiate close through the viewport.
    pub fn saved(&mut self, ui: &Value) -> Option<bool> {
        if !ui.is_object() {
            return None;
        }
        match self.app {
            App::Video | App::Motion | App::Sound => {
                let project = self.execute(Intent::Inspect).ok()?;
                project["dirty"].as_bool().map(|dirty| !dirty)
            }
            App::Vector => ui["documents"]
                .as_array()?
                .iter()
                .try_fold(true, |saved, doc| Some(!doc["dirty"].as_bool()? && saved)),
            App::Photo | App::Animation => None,
        }
    }
    /// Progress is None on a heartbeat. Returning an error cancels this session's worker.
    pub fn execute_with(
        &mut self,
        intent: Intent<'_>,
        event: &mut dyn FnMut(Option<&Value>) -> Result<()>,
    ) -> Result<Value> {
        let (name, params) = intent.encode(self.app)?;
        let mut result = self
            .dispatch(name, params, event)
            .with_context(|| format!("{:?} could not complete {name}", self.app))?;
        if matches!(intent, Intent::Import(_)) {
            ensure!(
                result["errors"].as_array().is_none_or(Vec::is_empty),
                "Media import failed. Check that the file can be read."
            );
        }
        if matches!(intent, Intent::Timeline) && self.app == App::Video {
            // A never-moved playhead is absent from a fresh sequence.
            let ticks = result["playhead"].as_i64().unwrap_or_default();
            result
                .as_object_mut()
                .context("Check the active Video timeline.")?
                .insert(
                    "playhead_s".into(),
                    json!(ticks as f64 / crate::intent::VIDEO_TICKS_PER_SECOND),
                );
        }
        if matches!(intent, Intent::CaptionTracks) {
            let mut tracks = result["tracks"]
                .as_array()
                .context("Cannot read caption tracks.")?
                .clone();
            for track in &mut tracks {
                for cue in track["captions"]
                    .as_array_mut()
                    .context("Cannot read captions.")?
                {
                    for field in ["start", "end"] {
                        let ticks = cue[field].as_i64().context("Cannot read caption time.")?;
                        cue[field] = json!(ticks as f64 / crate::intent::VIDEO_TICKS_PER_SECOND);
                    }
                }
            }
            return Ok(Value::Array(tracks));
        }
        if matches!(intent, Intent::Export(_) | Intent::Render) {
            ensure!(
                result["offlineMedia"].as_array().is_none_or(Vec::is_empty),
                "Media went offline. Relink it before exporting."
            );
            ensure!(
                result["failed"].as_u64().unwrap_or_default() == 0,
                "Render failed. Check the composition and retry."
            );
        }
        Ok(result)
    }
    fn dispatch(
        &mut self,
        name: &str,
        params: Value,
        event: &mut dyn FnMut(Option<&Value>) -> Result<()>,
    ) -> Result<Value> {
        let map = self.app.map();
        match &mut self.backend {
            Backend::Live {
                control,
                check_editor,
            } => {
                if *check_editor {
                    let inspect = map
                        .control
                        .get("ui.inspect")
                        .context("Missing editor inspection command.")?;
                    let state = control.request(inspect, json!({}))?;
                    ensure!(
                        self.app.matches_editor(&state),
                        "The wrong editor answered. Restart the workspace and retry."
                    );
                    *check_editor = false;
                    if name == "ui.inspect" {
                        return Ok(state);
                    }
                }
                if let Some(method) = map.control.get(name) {
                    return control.request(method, params);
                }
                if let Some(cmd) = map.engine.get(name) {
                    return control.engine(cmd, params);
                }
                bail!("This edit requires the module's MCP session.")
            }
            Backend::Stdio(mcp) => {
                if let Some(tool) = map.tools.get(name) {
                    return mcp.call(tool, params, event);
                }
                let Some(id) = map.engine.get(name) else {
                    bail!("This edit is unavailable headless. Open the module and retry.")
                };
                let (tool, key) = match self.app {
                    App::Sound => ("execute", "command"),
                    App::Animation => ("anicraft_run", "command"),
                    _ => ("command_run", "id"),
                };
                mcp.call(tool, json!({(key):id,"params":params}), event)
            }
        }
    }
}
/// Read a video project in a new CLI process. This also catches bad paths and corrupt files.
pub fn inspect_sequence(path: &Path) -> Result<Value> {
    let _lease = App::Video.lease()?;
    let out = project::worker_command(App::Video.cli())
        .arg("--project")
        .arg(path)
        .args(["inspect", "sequence"])
        .output()?;
    ensure!(
        out.status.success(),
        "Video could not reopen the project. Check its media and project file."
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}
