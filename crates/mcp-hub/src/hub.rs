use crate::{capabilities, tools::app};
use acp_client::{read_message, write_message};
use anyhow::{Context, Result, bail, ensure};
use craft_adapter::{App, Endpoint, Intent, Session};
use media_brain::{Index, Library};
use planner::{Brief, EditPlan, agent, review};
use project::{Project, save_json};
use render_farm::{Output, Queue};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, Write},
    path::{Path, PathBuf},
};

pub struct Hub {
    project: Project,
    server: String,
    editor: Option<Session>,
    endpoint: Option<Endpoint>,
    queue: Queue,
    allowed: Vec<Value>,
    #[cfg(feature = "translations")]
    pub(crate) captions: Option<crate::captions::Draft>,
}
fn string<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    let text = args[key].as_str().context("Enter a value.")?;
    ensure!(
        !text.trim().is_empty() && text.chars().count() <= 2000,
        "Use a short, non-empty value."
    );
    Ok(text)
}
fn id(args: &Value) -> Result<&str> {
    let v = string(args, "id")?;
    ensure!(
        (1..=10).any(|n| v == format!("v{n}")),
        "Choose a version in this project."
    );
    Ok(v)
}
fn at(args: &Value) -> Result<f64> {
    args["at_s"]
        .as_f64()
        .filter(|&s| (0.0..=14400.).contains(&s))
        .context("Choose a time inside the edit.")
}
fn comment_id(args: &Value) -> Result<u64> {
    args["comment"]
        .as_u64()
        .filter(|&n| n > 0)
        .context("Choose a review comment.")
}
fn digest(plan: &EditPlan) -> Value {
    json!({"id":plan.id,"strategy":plan.strategy,"duration_s":plan.duration(),"rationale":plan.rationale,
        "beats":plan.beats.iter().map(|b|json!([b.role,b.script_line])).collect::<Vec<_>>(),"flags":plan.flagged_lines})
}
fn safe_tree(root: &Path) -> Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        ensure!(
            !ty.is_symlink(),
            "Relink the project files inside the project folder."
        );
        if ty.is_dir() {
            safe_tree(&entry.path())?;
        }
    }
    Ok(())
}
impl Hub {
    pub fn new(root: &Path, server: &str) -> Result<Self> {
        let allowed = capabilities(server);
        ensure!(
            !allowed.is_empty(),
            "Choose a project or editor tool server."
        );
        let project = Project::open(root)?;
        for child in [
            "index.sqlite",
            "project.toml",
            "media",
            "plans",
            "craft",
            "renders",
            "history.jsonl",
            "assets.json",
        ] {
            project.scoped(Path::new(child))?;
        }
        let progress = project.scoped(Path::new("renders/job.json"))?;
        let queue = Queue::new(move |e| {
            let _ = save_json(&progress, &e);
        });
        Ok(Self {
            project,
            server: server.into(),
            editor: None,
            endpoint: None,
            allowed,
            #[cfg(feature = "translations")]
            captions: None,
            queue,
        })
    }
    /// Keep bridge credentials with the desktop host. The remote agent sees
    /// the same project-scoped tool names as in a headless session.
    pub fn live(&mut self, endpoint: &Endpoint) -> Result<()> {
        ensure!(
            app(&self.server) == Some(endpoint.app),
            "Choose the matching editor."
        );
        // An agent can query or seek an open document, never replace it.
        self.allowed.retain(|tool| {
            !tool["name"]
                .as_str()
                .is_some_and(|name| name.ends_with(".open"))
        });
        self.editor = None;
        self.endpoint = Some(endpoint.clone());
        Ok(())
    }
    pub(crate) fn render_queue(&mut self, queue: Queue) {
        self.queue = queue;
    }
    #[cfg(feature = "translations")]
    pub(crate) fn captions_only(&mut self, draft: crate::captions::Draft) {
        if self.server == "cutroom-project" {
            self.allowed = crate::captions::tools();
            self.captions = Some(draft);
        } else {
            self.allowed
                .retain(|tool| tool["annotations"]["readOnlyHint"] == true);
        }
    }
    fn read<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T> {
        Ok(serde_json::from_slice(&fs::read(
            self.project.scoped(Path::new(name))?,
        )?)?)
    }
    fn brief(&self) -> Result<Brief> {
        self.read("brief.json")
    }
    fn library(&self) -> Result<Library> {
        let lib = Index::open(&self.project.root)?.load()?;
        for m in &lib.media {
            ensure!(
                planner::editable(m)
                    && m.path
                        .canonicalize()?
                        .starts_with(self.project.root.join("media")),
                "Relink each source inside this project."
            );
            if let Some(proxy) = &m.proxy {
                ensure!(
                    proxy
                        .canonicalize()?
                        .starts_with(self.project.root.join("proxies")),
                    "Relink the proxy in this project."
                );
            }
        }
        Ok(lib)
    }
    fn plans(&self) -> Result<Vec<EditPlan>> {
        let n = self.brief()?.versions;
        ensure!((1..=10).contains(&n), "Choose one to ten versions.");
        (1..=n)
            .map(|i| self.read(&format!("plans/v{i}.json")))
            .collect()
    }
    fn write(&self, lib: &Library, plan: &EditPlan) -> Result<()> {
        review::save_plan(&self.project, lib, plan, "agent", "Updated the storyboard")?;
        Ok(())
    }
    fn project_call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let brief = self.brief()?;
        Ok(match name {
            "get_brief" => json!({"brief":Project::open(&self.project.root)?.settings.brief,"options":brief}),
            "write_brief" => {
                let mut project = Project::open(&self.project.root)?;
                let prior = project.settings.brief.clone();
                project.settings.brief = string(args, "brief")?.to_owned();
                project.save()?;
                project.record("agent", name, json!({"before":prior,"after":project.settings.brief}))?;
                json!({"saved":true})
            }
            "get_brand_kit" => {
                if self.project.root.join("brand.json").is_file() {
                    self.read("brand.json")?
                } else {
                    json!({"kit":self.project.settings.brand_kit})
                }
            }
            "get_styles" => json!({"active":brief.style,"starters":style_lib::starters()}),
            "get_comments" => json!(review::comments(&self.project)?),
            "add_comment" => json!(review::add_comment(&self.project, "agent", id(args)?, at(args)?, string(args, "text")?)?),
            "suggest_edit" => json!(review::propose(&self.project, &self.library()?, comment_id(args)?)?),
            "resolve_comment" => {
                let plan: EditPlan = serde_json::from_value(args["plan"].clone())?;
                json!(review::resolve(&self.project, &self.library()?, comment_id(args)?, &plan, string(args, "summary")?, "agent")?)
            }
            "mix_versions" => json!(review::mix_versions(&self.project, &self.library()?, id(args)?, [string(args, "hook")?, string(args, "middle")?, string(args, "ending")?], "agent")?),
            "undo" | "redo" => {
                let direction = if name == "undo" { review::Direction::Undo } else { review::Direction::Redo };
                digest(&review::restore(&self.project, &self.library()?, id(args)?, direction, "agent")?)
            }
            "get_history" => json!(
                self.project
                    .history()?
                    .into_iter()
                    .rev()
                    .take(30)
                    .map(|e| json!({"time_ms":e["time_ms"],"actor":e["actor"],"action":e["action"],"id":e["detail"]["id"]}))
                    .collect::<Vec<_>>()
            ),
            "get_plan" => self.read(&format!("plans/{}.json", id(args)?))?,
            "prepare_versions" => {
                let lib = self.library()?;
                let mut plans = planner::plan_versions(&lib, &brief)?;
                if let Some(r) = args.get("rationales") {
                    let reasons: Vec<String> = serde_json::from_value(r.clone())?;
                    ensure!(reasons.len() == plans.len(), "Write one rationale per version.");
                    for (p, reason) in plans.iter_mut().zip(reasons) {
                        p.rationale = reason;
                        p.validate(&lib)?;
                    }
                }
                for plan in &plans {
                    self.write(&lib, plan)?;
                }
                json!(plans.iter().map(digest).collect::<Vec<_>>())
            }
            "list_plans" => json!(self.plans()?.iter().map(digest).collect::<Vec<_>>()),
            "script_from_footage" => json!(planner::script_from_footage(&self.library()?)),
            "hooks" => json!(planner::hooks(&self.library()?)),
            "missing_shot_graphic" => {
                let line = args["line"].as_u64().context("Choose a missing line.")?;
                let lib = self.library()?;
                let missing = lib.missing().find(|l| l.number == line as usize).context("This line is already covered.")?;
                json!({"kind":"missing_shot_card","text":missing.text,"at_s":0.0,"duration_s":2.0})
            }
            "write_plan" => {
                let plan: EditPlan = serde_json::from_value(args["plan"].clone())?;
                self.write(&self.library()?, &plan)?;
                json!({"id":plan.id,"saved":true})
            }
            "plan_versions" | "validate_plan" => agent::call(&self.project, &self.library()?, &brief, name, args)?,
            _ => bail!("Choose a project tool."),
        })
    }
    fn render_call(&self, name: &str, args: &Value) -> Result<Value> {
        if name == "job_status" {
            return Ok(self
                .read("renders/job.json")
                .unwrap_or(json!({"stage":"Ready"})));
        }
        let p = &self.project;
        let library = self.library()?;
        let plans = self.plans()?;
        for (i, plan) in plans.iter().enumerate() {
            ensure!(
                plan.id == format!("v{}", i + 1),
                "Restore the storyboard version order."
            );
            plan.validate(&library)?;
        }
        for folder in ["craft", "renders", "plans"] {
            safe_tree(&p.root.join(folder))?;
        }
        let result = match name {
            "preview" => {
                let outputs = render_farm::previews(p, &library, &plans, &self.queue)?;
                json!({"ready":outputs.len(),"files":outputs.iter().map(|o|&o.movie).collect::<Vec<_>>()})
            }
            "export" => {
                let previews: Vec<Output> = self.read("renders/previews/index.json")?;
                for o in &previews {
                    p.scoped(&o.movie)?;
                }
                let report = render_farm::export(p, &library, &plans, previews, &self.queue)?;
                json!({"movies":report.versions,"thumbnails":report.pack.thumbnails.len(),"report":"report.json"})
            }
            "frame" => {
                let version = id(args)?;
                let at = at(args)?;
                ensure!(
                    plans.iter().any(|p| p.id == version && at < p.duration()),
                    "Choose a frame inside the edit."
                );
                let path = PathBuf::from(format!("renders/previews/{version}-{at:.3}.png"));
                render_farm::frame(
                    p,
                    &PathBuf::from(format!("craft/film/{version}-preview.fcproj")),
                    at,
                    &p.root.join(&path),
                    &self.queue,
                )?;
                json!({"frame":path})
            }
            _ => bail!("Choose a render tool."),
        };
        p.record("agent", name, result.clone())?;
        Ok(result)
    }
    fn editor_document(&self, app: App, args: &Value) -> Result<PathBuf> {
        let index = args
            .get("index")
            .map_or(Some(1), Value::as_u64)
            .filter(|i| (1..=100).contains(i))
            .context("Choose a project asset.")?;
        let relative = match app {
            App::Video => {
                let version = id(args)?;
                let master = format!("craft/film/{version}.fcproj");
                if self.project.root.join(&master).is_file() {
                    master
                } else {
                    format!("craft/film/{version}-preview.fcproj")
                }
            }
            App::Sound => format!("craft/sound/{}/mix.scraft", id(args)?),
            App::Photo => {
                id(args)?;
                format!("craft/photo/cover-{index}.psd")
            }
            App::Motion => {
                let version = id(args)?;
                let plan: EditPlan = self.read(&format!("plans/{version}.json"))?;
                let (w, h) = plan.target.aspect.dimensions(false);
                let kind = plan
                    .beats
                    .iter()
                    .flat_map(|b| &b.motion_graphics)
                    .nth(index as usize - 1)
                    .context("Choose a graphic in this version.")?
                    .kind;
                format!("craft/motion/{version}/{w}x{h}/{index:02}-{kind:?}.ecproj")
            }
            App::Vector | App::Animation => {
                return render_farm::artwork::Design::latest(&self.project, app)
                    .map(|(_, document)| document)
                    .context("Save artwork or a scene in this project first.");
            }
        };
        self.project.scoped(Path::new(&relative))
    }
    fn editor_call(&mut self, app: App, name: &str, args: &Value) -> Result<Value> {
        let verb = name
            .split_once('.')
            .context("Use a qualified editor tool.")?
            .1;
        let path = (verb == "open")
            .then(|| self.editor_document(app, args))
            .transpose()?;
        if self.editor.is_none() {
            self.editor = Some(match &self.endpoint {
                Some(ep) => Session::bridge(ep, &self.project.root)?,
                None => Session::headless(app, &self.project.root)?,
            });
        }
        let session = self.editor.as_mut().unwrap();
        let intent = match verb {
            "open" => Intent::Open(path.as_ref().unwrap()),
            "timeline" => Intent::Timeline,
            "inspect" => Intent::Inspect,
            "seek" => Intent::Seek(at(args)?),
            _ => bail!("Choose a supported editor action."),
        };
        let result = session.execute(intent)?;
        if verb == "seek" {
            self.project
                .record("agent", name, json!({"at_s":at(args)?}))?;
        }
        Ok(result)
    }
    pub fn call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let tool = self
            .allowed
            .iter()
            .find(|t| t["name"] == name)
            .context("Tool unavailable for this project.")?;
        let schema = &tool["inputSchema"];
        let fields = args
            .as_object()
            .context("Supply the tool's input fields.")?;
        ensure!(
            fields.keys().all(|k| schema["properties"].get(k).is_some()),
            "Only documented project fields are accepted."
        );
        if let Some(required) = schema["required"].as_array() {
            ensure!(
                required
                    .iter()
                    .all(|k| k.as_str().is_some_and(|s| fields.contains_key(s))),
                "Check required tool fields."
            );
        }
        #[cfg(feature = "translations")]
        if let Some(draft) = self.captions.as_mut() {
            return draft.call(name, args);
        }
        match self.server.as_str() {
            "cutroom-index" => {
                media_brain::service::query(&Index::open(&self.project.root)?, name, args)
            }
            "cutroom-project" => self.project_call(name, args),
            "cutroom-render" => self.render_call(name, args),
            s => self.editor_call(app(s).unwrap(), name, args),
        }
    }
    pub fn handle(&mut self, request: &Value) -> Option<Value> {
        let id = request.get("id")?;
        let p = &request["params"];
        let result = match request["method"].as_str()? {
            "initialize" => {
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":self.server,"version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools":self.allowed}),
            "tools/call" => {
                let name = p["name"].as_str().unwrap_or_default();
                let args = p.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match self.call(name, &args) {
                    Ok(result) => {
                        json!({"content":[{"type":"text","text":result.to_string()}],"isError":false})
                    }
                    Err(_) => {
                        json!({"content":[{"type":"text","text":"The project action could not finish. Check its fields, local sources and editor installation."}],"isError":true})
                    }
                }
            }
            _ => {
                return Some(
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Choose a listed project tool."}}),
                );
            }
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
    pub fn serve(&mut self, mut reader: impl BufRead, mut writer: impl Write) -> Result<()> {
        while !reader.fill_buf()?.is_empty() {
            let request = read_message(&mut reader)?;
            if let Some(reply) = self.handle(&request) {
                write_message(&mut writer, &reply)?;
            }
        }
        Ok(())
    }
}
