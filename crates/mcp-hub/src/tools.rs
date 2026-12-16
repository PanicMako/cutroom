use craft_adapter::App;
use serde_json::{Value, json};
pub fn craft_name(app: App) -> &'static str {
    match app {
        App::Video => "video",
        App::Motion => "motion",
        App::Photo => "photo",
        App::Sound => "sound",
        App::Vector => "vector",
        App::Animation => "animation",
    }
}
pub fn app(server: &str) -> Option<App> {
    craft_adapter::APPS
        .into_iter()
        .find(|&a| server == craft_name(a))
}
pub(crate) fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
    read: bool,
) -> Value {
    json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
        "annotations":{"readOnlyHint":read,"openWorldHint":false,"destructiveHint":false}})
}
fn simple(name: &str, description: &str, read: bool) -> Value {
    tool(name, description, json!({}), &[], read)
}
pub fn capabilities(server: &str) -> Vec<Value> {
    let id = json!({"type":"string","pattern":"^v([1-9]|10)$"});
    let time = json!({"type":"number","minimum":0});
    let text = json!({"type":"string","minLength":1,"maxLength":2000});
    match server {
        "cutroom-index" => media_brain::service::tools(),
        "cutroom-project" => {
            let mut list = planner::agent::tools();
            let comment = json!({"type":"integer","minimum":1});
            for s in &mut list {
                s["annotations"] = json!({"readOnlyHint":s["name"]!="write_plan","openWorldHint":false,"destructiveHint":false});
            }
            let mut resolve = list
                .iter()
                .find(|tool| tool["name"] == "write_plan")
                .unwrap()
                .clone();
            resolve["name"] = json!("resolve_comment");
            resolve["description"] = json!(
                "Save a validated change in the commented beat or music bed, resolve its note and return an exact diff. Leave other beats untouched."
            );
            resolve["inputSchema"]["properties"]["comment"] = comment.clone();
            resolve["inputSchema"]["properties"]["summary"] =
                json!({"type":"string","minLength":1,"maxLength":240});
            resolve["inputSchema"]["required"] = json!(["comment", "plan", "summary"]);
            list.push(resolve);
            list.extend([
                simple("authoring_guide","List indexed source aliases, matched voice takes, minimum timings, delivery constraints and compact EditPlan notation. You choose all shots and their order.",true),
                simple("get_brief","Read the project brief, delivery settings and style.",true),
                tool("write_brief","Save the creative brief.",json!({"brief":text}),&["brief"],false),
                simple("get_brand_kit","Read the selected logo, type and color settings.",true),
                simple("get_styles","Read numeric style constraints and starter cards.",true),
                simple("get_comments","Read the current review discussion.",true),
                tool("add_comment","Add a timestamped editing note.",json!({"id":id,"at_s":time,"text":text}),&["id","at_s","text"],false),
                tool("suggest_edit","Propose the smallest local edit at a comment without writing a plan.",json!({"comment":comment}),&["comment"],true),
                tool("mix_versions","Copy an opening, middle and ending into an existing version. Keep each source timing and record an undoable change.",json!({"id":id,"hook":id,"middle":id,"ending":id}),&["id","hook","middle","ending"],false),
                tool("undo","Undo the last edit on this version.",json!({"id":id}),&["id"],false),
                tool("redo","Reapply an undone edit on this version.",json!({"id":id}),&["id"],false),
                simple("get_history","Read recent project actions.",true),
                tool("get_plan","Read an editable storyboard.",json!({"id":id}),&["id"],true),
                tool("prepare_versions","Optional rule-based starting point. Saves the rule planner’s choices and records them as prepared. For agent-authored edits use validate_plan and write_plan.",json!({"rationales":{"type":"array","items":{"type":"string","minLength":1,"maxLength":200},"maxItems":10}}),&[],false),
                simple("list_plans","Check all storyboards, durations, strategies and missing shots.",true),
                simple("script_from_footage","Propose a script using only recorded speech.",true),
                simple("hooks","Suggest opening moments from indexed takes.",true),
                tool("missing_shot_graphic","Propose an editable graphic for the missing script line.",json!({"line":{"type":"integer","minimum":1}}),&["line"],true)
            ]);
            crate::author::extend_schema(&mut list);
            list
        }
        "cutroom-render" => vec![
            simple(
                "preview",
                "Render all approved storyboards at preview resolution first. Wait for completion.",
                false,
            ),
            simple(
                "export",
                "Export approved previews at full resolution, create three covers and the delivery report. Wait for completion.",
                false,
            ),
            simple(
                "job_status",
                "Read the latest render progress or result.",
                true,
            ),
            tool(
                "frame",
                "Render one frame from a version in the project.",
                json!({"id":id,"at_s":time}),
                &["id", "at_s"],
                false,
            ),
        ],
        persona if app(persona).is_some() => {
            let open = if matches!(persona, "vector" | "animation") {
                simple(
                    &format!("{persona}.open"),
                    "Open the latest artwork or scene saved in this project.",
                    true,
                )
            } else {
                tool(
                    &format!("{persona}.open"),
                    "Open this project's editable version.",
                    json!({"id":id,"index":{"type":"integer","minimum":1,"maximum":100}}),
                    &["id"],
                    true,
                )
            };
            let mut tools = vec![
                open,
                simple(
                    &format!("{persona}.inspect"),
                    "Inspect the active project through the editor's public MCP.",
                    true,
                ),
            ];
            if persona == "video" {
                tools.extend([
                    simple(
                        "video.timeline",
                        "Read the editable sequence in the active Video project.",
                        true,
                    ),
                    tool(
                        "video.seek",
                        "Go to a time in the active timeline.",
                        json!({"at_s":time}),
                        &["at_s"],
                        false,
                    ),
                ]);
            }
            tools
        }
        _ => vec![],
    }
}
