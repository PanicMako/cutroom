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
            craft_adapter::APPS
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
    run_scoped(manager, request, editors, queue, None, notify)
}

pub fn run_scoped(
    manager: &Manager,
    request: SessionRequest<'_>,
    editors: &[craft_adapter::Endpoint],
    queue: Option<render_farm::Queue>,
    approval: Option<crate::Approval>,
    notify: impl FnMut(Event) -> bool,
) -> Result<Completed> {
    let p = request.project;
    let brief: planner::Brief = serde_json::from_slice(&std::fs::read(p.root.join("brief.json"))?)?;
    let access = crate::access::Access {
        purpose: crate::access::Purpose::Task(request.action),
        stop: manager.stop.clone(),
        approve: approval,
        ..Default::default()
    };
    let servers =
        crate::TaskServers::scoped(&p.root, request.binary, editors, queue.clone(), access)?;
    let guidance = planner::agent::VERSIONS.replace("{{versions}}", &brief.versions.to_string());
    let instruction = match request.action {
        Action::Comment(_) => planner::agent::COMMENT,
        Action::Storyboard => {
            "Create and save the storyboards yourself as described below. Stop before rendering."
        }
        Action::Preview => {
            "The user approved the existing storyboards. Call preview on cutroom-render exactly once. Do not replan or export."
        }
        Action::Export => {
            "The user approved these existing previews. Call export on cutroom-render exactly once. Keep the current plans intact."
        }
        Action::All => {
            "The user has approved all stages of this batch export. Author and save your own plans as described below. After list_plans confirms every version, call preview once on cutroom-render and wait for completion. Then call export once on cutroom-render and verify the movie count. This is a new project. Do not stop before export finishes."
        }
    };
    let guidance = if matches!(request.action, Action::All | Action::Storyboard) {
        guidance.as_str()
    } else {
        ""
    };
    let prompt = format!(
        "{}\nRequested task {:?}. {}\nNumber of edits {}. Strategy order {}. {guidance}\nWork solely through the supplied MCP servers. Respond in one sentence when done.",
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
    if matches!(request.action, Action::Storyboard | Action::All) {
        for n in 1..=brief.versions {
            let id = format!("v{n}");
            let row=history.iter().skip(prior).rev().find(|e|e["actor"]=="agent" && e["action"]=="write_plan" && e["detail"]["id"]==id)
                .context("The agent did not save every requested storyboard. Review the versions and retry.")?;
            let evidence = &row["detail"]["planning"];
            ensure!(
                evidence["validated"] == true
                    && evidence["brief_read"] == true
                    && evidence["index_read"] == true
                    && row["detail"]["after"]
                        == serde_json::to_value(planner::agent::read_plan(&p.root, &id)?)?,
                "The agent must read the index and brief, validate and save every storyboard itself."
            );
        }
    }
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
