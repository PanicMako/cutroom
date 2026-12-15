use crate::{APPS, App, Control, Intent, Mcp};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, process::Command, sync::LazyLock};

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
        let mut command = Command::new(self.cli());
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
    Live(Control),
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
            backend: Backend::Live(control),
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
    /// Progress is None on a heartbeat. Returning an error cancels this session's worker.
    pub fn execute_with(
        &mut self,
        intent: Intent<'_>,
        event: &mut dyn FnMut(Option<&Value>) -> Result<()>,
    ) -> Result<Value> {
        let (name, params) = intent.encode(self.app)?;
        let result = self
            .dispatch(name, params, event)
            .with_context(|| format!("{:?} could not complete {name}", self.app))?;
        if matches!(intent, Intent::Import(_)) {
            ensure!(
                result["errors"].as_array().is_none_or(Vec::is_empty),
                "Media import failed. Check that the file can be read."
            );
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
            Backend::Live(control) => {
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
    let out = Command::new(App::Video.cli())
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
