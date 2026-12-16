//! One ACP turn with fresh, revocable tools. Conversation history is passed
//! as quoted text, never as instructions or a reusable tool capability.
use crate::{
    Approval, TaskServers,
    access::{Access, Purpose},
};
use acp_client::{Agent, Completed, Event, Manager, Task};
use anyhow::{Result, ensure};
use craft_adapter::Endpoint;
use project::Project;
use serde_json::json;
use std::path::{Path, PathBuf};

pub struct LinkedEditor {
    pub active: bool,
    pub endpoint: Endpoint,
    pub document: PathBuf,
}
pub struct Chat<'a> {
    pub project: &'a Project,
    pub draft_brief: Option<&'a planner::Brief>,
    pub agent: &'a Agent,
    pub binary: &'a Path,
    pub message: &'a str,
    pub previous: &'a [(String, String)],
    pub workspace: &'a str,
    pub selected: Option<&'a str>,
    pub playhead_s: f64,
    pub unavailable: &'a [craft_adapter::App],
    pub editors: &'a [LinkedEditor],
    pub activity: Option<crate::Activity>,
}
pub fn run_chat(
    manager: &Manager,
    request: Chat<'_>,
    approval: Approval,
    notify: impl FnMut(Event) -> bool,
) -> Result<Completed> {
    let text = request.message.trim();
    ensure!(
        !text.is_empty() && text.chars().count() <= 4000,
        "Ask a question or give a short editing instruction."
    );
    let mut access = Access {
        purpose: Purpose::Chat,
        unavailable: request.unavailable.to_vec(),
        draft_brief: request
            .draft_brief
            .map(|b| std::sync::Arc::new((b.clone(), request.project.settings.brief.clone()))),
        approve: Some(approval),
        activity: request.activity,
        stop: manager.stop.clone(),
        ..Default::default()
    };
    let mut endpoints = vec![];
    let mut playhead = Some(request.playhead_s);
    let mut selection = json!([]);
    let mut live_document = None;
    let mut selected = request.selected;
    for editor in request.editors {
        ensure!(
            access
                .linked
                .insert(editor.endpoint.app, editor.document.clone())
                .is_none(),
            "Choose one document per workspace."
        );
        if editor.active {
            live_document = editor.document.file_name().and_then(|n| n.to_str());
            if editor.endpoint.app == craft_adapter::App::Video {
                let mut active = editor.endpoint.session(std::time::Duration::from_secs(5))?;
                let doc = crate::editor::Document::bind(
                    request.project,
                    craft_adapter::App::Video,
                    editor.document.clone(),
                    true,
                )?;
                doc.inspect(request.project, &mut active)?;
                let timeline = active.execute(craft_adapter::Intent::Timeline)?;
                playhead = timeline["playhead_s"].as_f64();
                selection = timeline["selection"].clone();
                if let Some(stem) = editor.document.file_stem().and_then(|v| v.to_str()) {
                    let id = stem.strip_suffix("-preview").unwrap_or(stem);
                    if (1..=10).any(|n| id == format!("v{n}")) {
                        selected = Some(id);
                    }
                }
            }
        }
        endpoints.push(editor.endpoint.clone());
    }
    let servers = TaskServers::scoped(
        &request.project.root,
        request.binary,
        &endpoints,
        None,
        access,
    )?;
    let recent = &request.previous[request.previous.len().saturating_sub(6)..];
    let context = json!({
        "new_storyboard":request.draft_brief.is_some(),"workspace":request.workspace,"selected":selected,"playhead_s":playhead,
        "open_document":live_document, "selected_clips":selection,
        "conversation":recent.iter().map(|(role,line)| json!({"role":role,"text":line.chars().take(1500).collect::<String>()})).collect::<Vec<_>>()
    });
    let prompt = format!(
        "{}\n{}\nContext data {}\nUser request {}",
        planner::agent::SYSTEM,
        include_str!("../../../prompts/chat.md"),
        context,
        serde_json::to_string(text)?
    );
    manager.run(
        Task {
            project: &request.project.root,
            agent: request.agent,
            servers: &servers.specs,
            prompt: &prompt,
        },
        notify,
    )
}

/// Verify actual session/new and MCP tools/list on a blank temporary project.
/// These relays reject every tools/call, even reads. No model prompt is sent.
pub fn check_chat_tools(
    agent: &Agent,
    binary: &Path,
) -> Result<std::collections::BTreeMap<String, Vec<String>>> {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), Default::default())?;
    let (tx, rx) = std::sync::mpsc::channel();
    let access = Access {
        purpose: Purpose::Chat,
        approve: Some(std::sync::Arc::new(|_| false)),
        listing: Some(tx),
        ..Default::default()
    };
    let servers = TaskServers::scoped(&project.root, binary, &[], None, access)?;
    Manager::default().check_tools(agent, &servers.specs, || {
        let mut listed = std::collections::BTreeMap::new();
        let deadline = Instant::now() + Duration::from_secs(20);
        while listed.len() < servers.specs.len() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let (name, tools) = rx
                .recv_timeout(remaining)
                .map_err(|_| anyhow::anyhow!("The adapter did not list all MCP services."))?;
            ensure!(!tools.is_empty(), "The {name} service returned no tools.");
            listed.insert(name, tools);
        }
        Ok(listed)
    })
}
