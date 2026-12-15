//! A bounded, text-only translation draft. No tool accepts a filename,
//! a time range, a voice, a consent decision or an export command.
use crate::{TaskServers, tools::tool};
use acp_client::{Agent, Event, Manager, Task};
use anyhow::{Context, Result, bail, ensure};
use planner::EditPlan;
use project::Project;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc,
        mpsc::{self, SyncSender},
    },
};

#[derive(Clone)]
pub(crate) struct Draft {
    language: String,
    plan: Arc<EditPlan>,
    tx: SyncSender<Vec<String>>,
}
pub(crate) fn tools() -> Vec<Value> {
    vec![
        tool(
            "get_caption_lines",
            "Get this cut's captions and target language. Preserve cue order.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "submit_caption_draft",
            "Submit one translated string per caption, in order, for local review.",
            json!({"lines":{"type":"array","minItems":1,"maxItems":5000,"items":{"type":"string","minLength":1,"maxLength":240}}}),
            &["lines"],
            false,
        ),
    ]
}
impl Draft {
    pub(crate) fn call(&self, name: &str, args: &Value) -> Result<Value> {
        match name {
            "get_caption_lines" => Ok(
                json!({"language":self.language,"lines":self.plan.cues().into_iter().map(|c|c.text).collect::<Vec<_>>()}),
            ),
            "submit_caption_draft" => {
                let lines: Vec<String> = serde_json::from_value(args["lines"].clone())?;
                render_farm::edition::replace_captions(&mut self.plan.as_ref().clone(), &lines)?;
                self.tx
                    .try_send(lines)
                    .context("This draft was already submitted.")?;
                Ok(json!({"submitted":true}))
            }
            _ => bail!("Choose a translation tool."),
        }
    }
}
pub struct Translation<'a> {
    pub project: &'a Project,
    pub agent: &'a Agent,
    pub binary: &'a Path,
    pub language: &'a str,
    pub plan: &'a EditPlan,
}
pub fn translate(
    manager: &Manager,
    request: Translation<'_>,
    notify: impl FnMut(Event) -> bool,
) -> Result<Vec<String>> {
    let Translation {
        project,
        agent,
        binary,
        language,
        plan,
    } = request;
    ensure!(
        render_farm::edition::valid_language(language) && (1..=5000).contains(&plan.cues().len()),
        "Check the language and caption count."
    );
    let (tx, rx) = mpsc::sync_channel(1);
    let draft = Draft {
        language: language.into(),
        plan: Arc::new(plan.clone()),
        tx,
    };
    let group = TaskServers::caption_task(&project.root, binary, draft)?;
    let task = Task {
        project: &project.root,
        agent,
        servers: &group.specs,
        prompt: include_str!("../../../prompts/translate.md"),
    };
    let done = manager.run(task, notify)?;
    let lines = rx.try_recv().context("The agent did not return a draft.")?;
    ensure!(
        done.calls >= 2,
        "Read the original captions before submitting."
    );
    project.record(
        "agent",
        "draft_captions",
        json!({"id":plan.id,"language":language,"lines":lines.len()}),
    )?;
    Ok(lines)
}
