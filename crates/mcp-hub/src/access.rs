//! Capabilities are enforced in the host, independently of ACP permission
//! notifications. The agent never gets the relays' approval callback.
use crate::{Action, author::Reads};
use acp_client::Stop;
use anyhow::Result;
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

pub type Approval = Arc<dyn Fn(String) -> bool + Send + Sync>;
pub type Activity = Arc<dyn Fn(String, Option<bool>) + Send + Sync>;

#[derive(Debug, serde::Serialize)]
pub(crate) struct ToolIssue {
    field: String,
    rule: &'static str,
    correction: String,
}
impl ToolIssue {
    pub fn new(field: &str, rule: &'static str, correction: &str) -> Self {
        Self {
            field: field.into(),
            rule,
            correction: correction.into(),
        }
    }
}
impl std::fmt::Display for ToolIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.correction)
    }
}
impl std::error::Error for ToolIssue {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Purpose {
    #[default]
    Standalone,
    Task(Action),
    Chat,
}
#[derive(Clone, Default)]
pub(crate) struct Access {
    pub purpose: Purpose,
    /// The UI's pending settings are read-only until the first approved save.
    pub draft_brief: Option<Arc<(planner::Brief, String)>>,
    pub declined: Arc<std::sync::atomic::AtomicBool>,
    pub unavailable: Vec<craft_adapter::App>,
    pub linked: std::collections::HashMap<craft_adapter::App, std::path::PathBuf>,
    pub reads: Reads,
    pub stop: Stop,
    pub approve: Option<Approval>,
    pub activity: Option<Activity>,
    /// A diagnostic session may enumerate real chat schemas but cannot invoke them.
    pub listing: Option<std::sync::mpsc::Sender<(String, Vec<String>)>>,
    // Serialize explicit decisions, including simultaneous parallel tool calls.
    pub write: Arc<Mutex<()>>,
}
impl Access {
    pub fn permits(&self, tool: &Value) -> bool {
        let name = tool["name"].as_str().unwrap_or_default();
        if tool["annotations"]["readOnlyHint"] == true || name == "video.seek" {
            return true;
        }
        match self.purpose {
            Purpose::Standalone => !name.contains('.'),
            Purpose::Task(Action::Storyboard) => matches!(name, "prepare_versions" | "write_plan"),
            Purpose::Task(Action::All) => matches!(
                name,
                "prepare_versions" | "write_plan" | "preview" | "export"
            ),
            Purpose::Task(Action::Preview) => name == "preview",
            Purpose::Task(Action::Export) => name == "export",
            Purpose::Task(Action::Comment(_)) => name == "resolve_comment",
            Purpose::Chat => {
                if self.draft_brief.is_some() && !name.contains('.') && name != "write_plan" {
                    return false;
                }
                self.approve.is_some()
                    && (matches!(
                        name,
                        "write_plan"
                            | "add_comment"
                            | "undo"
                            | "redo"
                            | "mix_versions"
                            | "resolve_comment"
                    ) || name.contains('.'))
            }
        }
    }
    pub fn wait(&self) -> Result<()> {
        while self.stop.paused() && !self.stop.cancelled() {
            thread::park_timeout(Duration::from_millis(40));
        }
        if self.stop.cancelled() {
            return Err(ToolIssue::new(
                "action",
                "cancelled",
                "This request was stopped. Start a new request to make changes.",
            )
            .into());
        }
        Ok(())
    }
    pub fn confirm(&self, text: String) -> Result<()> {
        self.wait()?;
        use std::sync::atomic::Ordering;
        if self.declined.load(Ordering::Acquire)
            || self.approve.as_ref().is_none_or(|approve| !approve(text))
        {
            self.declined.store(true, Ordering::Release);
            return Err(ToolIssue::new("action","permission_denied","The user did not approve the edit. Leave the document unchanged and do not repeat the request.").into());
        }
        self.wait()
    }
}
