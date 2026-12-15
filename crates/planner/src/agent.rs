//! Protocol-independent project tools. The MCP host supplies the project and
//! library from the active session, never from paths provided by an agent.
use crate::{Brief, EditPlan, STRATEGIES, plan_versions};
use anyhow::{Context, Result, bail, ensure};
use media_brain::Library;
use project::Project;
use serde_json::{Value, json};
use std::path::Path;

pub const SYSTEM: &str = include_str!("../../../prompts/system.md");
pub const VERSIONS: &str = include_str!("../../../prompts/plan_versions.md");
pub const COMMENT: &str = include_str!("../../../prompts/apply_comment.md");
pub const HOOKS: &str = include_str!("../../../prompts/hooks.md");
pub const SCRIPT: &str = include_str!("../../../prompts/script_from_footage.md");
pub const GRAPHIC: &str = include_str!("../../../prompts/missing_shot_graphic.md");

pub fn prompt(brief: &Brief, info: &str, library: &Library) -> Result<String> {
    let context = json!({"brief":info,"options":brief,"strategies":STRATEGIES,
        "media":library.media.iter().filter(|m|crate::editable(m)).map(|m|json!({
            "id":m.id,"bin":m.bin,"duration_s":m.probe.duration,"flags":m.flags,
            "shots":m.shots(),"beats":m.audio.beats,"transcript":m.transcript()
        })).collect::<Vec<_>>(),"script":library.lines});
    Ok(format!(
        "{SYSTEM}\n{}\n{}\n",
        VERSIONS.replace("{{versions}}", &brief.versions.to_string()),
        serde_json::to_string(&context)?
    ))
}

pub fn tools() -> Vec<Value> {
    let plan = EditPlan::schema();
    let mut input = json!({"type":"object","additionalProperties":false,"required":["plan"],"properties":{"plan":plan}});
    // Schemars references are relative to the outer document.
    input["$defs"] = input["properties"]["plan"]["$defs"].take();
    input["properties"]["plan"]
        .as_object_mut()
        .unwrap()
        .remove("$defs");
    vec![
        json!({"name":"plan_versions","description":"Propose distinct storyboards from the current brief without writing files.","inputSchema":{"type":"object","properties":{},"additionalProperties":false}}),
        json!({"name":"validate_plan","description":"Check the edit against project media, timings and script coverage.","inputSchema":input}),
        json!({"name":"write_plan","description":"Validate and save one storyboard for this project.","inputSchema":input}),
    ]
}
pub fn read_plan(root: &Path, id: &str) -> Result<EditPlan> {
    ensure!(
        (1..=10).any(|n| id == format!("v{n}")),
        "Choose a storyboard from the project."
    );
    let plan: EditPlan =
        serde_json::from_slice(&std::fs::read(root.join(format!("plans/{id}.json")))?)?;
    ensure!(
        plan.id == id,
        "This storyboard was renamed. Restore its original filename."
    );
    Ok(plan)
}
pub fn write_plan(project: &Project, library: &Library, plan: &EditPlan) -> Result<()> {
    plan.validate(library)?;
    let directory = project.root.join("plans");
    ensure!(
        directory.canonicalize()? == directory,
        "Restore this project's plans folder before editing."
    );
    project::save_json(&directory.join(format!("{}.json", plan.id)), plan)
}
pub fn call(
    project: &Project,
    library: &Library,
    brief: &Brief,
    name: &str,
    args: &Value,
) -> Result<Value> {
    match name {
        "plan_versions" => Ok(serde_json::to_value(plan_versions(library, brief)?)?),
        "validate_plan" | "write_plan" => {
            let plan: EditPlan = serde_json::from_value(args["plan"].clone())
                .context("Check the EditPlan fields and try again.")?;
            if name == "write_plan" {
                write_plan(project, library, &plan)?
            } else {
                plan.validate(library)?
            }
            Ok(
                json!({"id":plan.id,"valid":true,"duration_s":plan.duration(),"saved":name=="write_plan"}),
            )
        }
        _ => bail!("Choose a planning tool from the current session."),
    }
}
