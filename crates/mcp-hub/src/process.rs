use acp_client::{Agent, Completed, Event, Manager, Server, Task};
use anyhow::{Context, Result, ensure};
use project::Project;
use std::path::{Path, PathBuf};

pub fn sibling(stem: &str) -> Result<PathBuf> {
    let name = format!("{stem}{}", std::env::consts::EXE_SUFFIX);
    let current = std::env::current_exe()?;
    let bin = current.parent().context("Check the application folder.")?;
    for dir in [bin, bin.parent().unwrap_or(bin)] {
        let file = dir.join(&name);
        if file.is_file() {
            return Ok(file.canonicalize()?);
        }
    }
    anyhow::bail!("The {stem} helper is missing. Build the workspace or repair the installation.")
}
pub fn servers(root: &Path, bin: &Path) -> Vec<Server> {
    crate::CORE_SERVERS
        .into_iter()
        .chain(
            [
                craft_adapter::App::Video,
                craft_adapter::App::Motion,
                craft_adapter::App::Photo,
                craft_adapter::App::Sound,
            ]
            .into_iter()
            .filter(|app| app.cli().is_file())
            .map(crate::craft_name),
        )
        .map(|name| {
            Server::stdio(
                name,
                bin.into(),
                vec![
                    "--server".into(),
                    name.into(),
                    "--project".into(),
                    root.to_string_lossy().into_owned(),
                ],
            )
        })
        .collect()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Storyboard,
    Preview,
    Export,
    Comment(u64),
    All,
}
pub struct SessionRequest<'a> {
    pub project: &'a Project,
    pub agent: &'a Agent,
    pub binary: &'a Path,
    pub action: Action,
}
pub fn run_task(
    manager: &Manager,
    request: SessionRequest<'_>,
    notify: impl FnMut(Event) -> bool,
) -> Result<Completed> {
    run_with_editors(manager, request, &[], None, notify)
}
pub fn run_with_editors(
    manager: &Manager,
    request: SessionRequest<'_>,
    editors: &[craft_adapter::Endpoint],
    queue: Option<render_farm::Queue>,
    notify: impl FnMut(Event) -> bool,
) -> Result<Completed> {
    let p = request.project;
    let brief: planner::Brief = serde_json::from_slice(&std::fs::read(p.root.join("brief.json"))?)?;
    let mut servers = crate::TaskServers::new(&p.root, request.binary, editors)?;
    if let Some(worker) = &queue {
        servers.use_queue(&p.root, worker.clone())?;
    }
    let instruction = match request.action {
        Action::Comment(_) => planner::agent::COMMENT,
        Action::Storyboard => {
            "Use summary from cutroom-index, get_brief and prepare_versions from cutroom-project. Only create and validate storyboards. Stop before rendering."
        }
        Action::Preview => {
            "The user approved the existing storyboards. Call preview on cutroom-render exactly once. Do not replan or export."
        }
        Action::Export => {
            "The user approved these existing previews. Call export on cutroom-render exactly once. Keep the current plans intact."
        }
        Action::All => {
            "The user has approved all stages of this batch export. Read summary on cutroom-index and get_brief on cutroom-project. Call prepare_versions ONCE with your own rationale per strategy in order. This tool creates, validates and saves all EditPlans. Then call preview ONCE on cutroom-render, wait for completion, and call export ONCE on cutroom-render. Do not stop before the export returns the expected movie count. Do not use any other tools or read the filesystem."
        }
    };
    let prompt = format!(
        "{}\nRequested task {:?}. {}\nNumber of edits {}. Strategy order {}. Work solely through the supplied MCP servers. Respond in one sentence when done.",
        planner::agent::SYSTEM,
        request.action,
        instruction,
        brief.versions,
        planner::STRATEGIES.join(", ")
    );
    let prior = p.history()?.len();
    let result = manager.run(
        Task {
            project: &p.root,
            agent: request.agent,
            servers: &servers.specs,
            prompt: &prompt,
        },
        notify,
    );
    if result.is_err()
        && let Some(worker) = queue
    {
        worker.control.cancel();
    }
    let result = result?;
    ensure!(
        result.calls > 0,
        "The agent made no tool calls. Check its MCP support and login."
    );
    let required: &[&str] = match request.action {
        Action::Storyboard => &["write_plan"],
        Action::Preview => &["preview"],
        Action::Comment(_) => &["resolve_comment"],
        Action::Export => &["export"],
        Action::All => &["write_plan", "preview", "export"],
    };
    let history = p.history()?;
    ensure!(
        required.iter().all(|&step| history
            .iter()
            .skip(prior)
            .any(|entry| entry["action"] == step && entry["actor"] == "agent")),
        "The agent left a step unfinished. Check the project history and retry."
    );
    let expected = match request.action {
        Action::Comment(id) => {
            ensure!(
                history
                    .iter()
                    .skip(prior)
                    .any(|item| item["actor"] == "agent"
                        && item["action"] == "resolve_comment"
                        && item["detail"]["comment"] == id)
                    && planner::review::comments(p)?.iter().any(|n| n.id == id
                        && n.resolved
                        && n.diff.as_ref().is_some_and(|d| !d.changes.is_empty())),
                "The agent left this note open. Review its reply and retry the edit."
            );
            "comments.json"
        }
        Action::Storyboard => "plans/v1.json",
        Action::Preview => "renders/previews/index.json",
        Action::Export | Action::All => "report.json",
    };
    ensure!(
        p.root.join(expected).is_file(),
        "The agent did not finish this stage. Check its tool access and retry."
    );
    Ok(result)
}
