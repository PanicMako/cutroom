//! Deterministic ACP peer. There is deliberately no dependency on the editor,
//! planner, index or renderer. The supplied MCP servers own all project IO.
use acp_client::{Server, read_message, write_message};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Stdio},
};

const SCRIPT: [&str; 3] = ["index.scan", "project.plan", "render.export"];
struct Peer {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
    tools: Vec<String>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Peer {
    fn launch(spec: &Server) -> Result<Self> {
        ensure!(
            spec.command.is_absolute() && spec.env.is_empty(),
            "Local project servers required."
        );
        let mut child = spec
            .launch_command()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut client = Self {
            child,
            stdin,
            stdout,
            id: 0,
            tools: vec![],
        };
        client.rpc("initialize",json!({"protocolVersion":"2025-06-18","clientInfo":{"name":"mock-agent","version":env!("CARGO_PKG_VERSION")},"capabilities":{}}))?;
        write_message(
            &mut client.stdin,
            &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        )?;
        let result = client.rpc("tools/list", json!({}))?;
        client.tools = result["tools"]
            .as_array()
            .context("Server has no tools.")?
            .iter()
            .filter_map(|v| v["name"].as_str().map(String::from))
            .collect();
        Ok(client)
    }
    fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        write_message(
            &mut self.stdin,
            &json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}),
        )?;
        loop {
            let response = read_message(&mut self.stdout)?;
            if response["id"] == self.id {
                return response
                    .get("result")
                    .cloned()
                    .context("MCP request failed.");
            }
        }
    }
    fn call(&mut self, name: &str, args: Value) -> Result<Value> {
        ensure!(self.tools.iter().any(|s| s == name), "Tool not advertised.");
        let result = self.rpc("tools/call", json!({"name":name,"arguments":args}))?;
        ensure!(result["isError"] != true, "MCP action did not finish.");
        Ok(serde_json::from_str(
            result["content"][0]["text"]
                .as_str()
                .context("Missing MCP reply.")?,
        )?)
    }
}
#[derive(Default)]
struct Agent {
    servers: BTreeMap<String, Peer>,
    serial: usize,
}
const SESSION: &str = "scripted-session";
fn update(out: &mut impl Write, u: Value) -> Result<()> {
    write_message(
        out,
        &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":SESSION,"update":u}}),
    )
}
fn say(out: &mut impl Write, text: &str) -> Result<()> {
    update(
        out,
        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}),
    )
}
impl Agent {
    fn call(
        &mut self,
        out: &mut impl Write,
        server: &str,
        name: &str,
        args: Value,
    ) -> Result<Value> {
        self.serial += 1;
        let id = format!("action-{}", self.serial);
        let title = if name.contains('.') {
            name.into()
        } else {
            format!("{server}.{name}")
        };
        update(
            out,
            json!({"sessionUpdate":"tool_call","toolCallId":id,"status":"in_progress","title":title,"kind":"other"}),
        )?;
        let result = self
            .servers
            .get_mut(server)
            .context("Missing required project service.")?
            .call(name, args);
        update(
            out,
            json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":if result.is_ok(){"completed"}else{"failed"},"title":title}),
        )?;
        result
    }
    fn script(&mut self, out: &mut impl Write, prompt: &str) -> Result<()> {
        if let Some((_, request)) = prompt.rsplit_once("\nUser request ") {
            let message: String = serde_json::from_str(request)?;
            let project = "cutroom-project";
            self.call(out, "cutroom-index", "summary", json!({}))?;
            self.call(out, project, "get_brief", json!({}))?;
            let context: Value = serde_json::from_str(
                prompt
                    .split_once("\nContext data ")
                    .unwrap()
                    .1
                    .split_once("\nUser request ")
                    .unwrap()
                    .0,
            )?;
            ensure!(
                context["conversation"]
                    .as_array()
                    .context("Missing conversation.")?
                    .iter()
                    .all(|entry| entry["text"] != "Add a lower third\nto v2"),
                "The stopped edit was forwarded to another agent session."
            );
            if message.starts_with("At the playhead in the selected storyboard") {
                let version = &context["selected"];
                self.call(out, project, "get_plan", json!({"id":version}))?;
                let result=self.call(out,project,"validate_plan",json!({
                    "revision":{"id":version,"changes":[{"op":"add_graphic","at_s":context["playhead_s"],"duration_s":0.5,"text":"Deep focus","kind":"lower_third"}]}
                }))?;
                self.call(
                    out,
                    project,
                    "write_plan",
                    json!({"validation_id":result["validation_id"]}),
                )?;
                self.call(out, project, "get_plan", json!({"id":version}))?;
                return say(out, "The title has been saved.");
            }
            if message == "Undo the chat edit" {
                self.call(out, project, "undo", json!({"id":"v2"}))?;
                return say(out, "Restored the original cut.");
            }
            if message == "Trim the opening picture in Video" {
                let timeline = self.call(out, "video", "video.timeline", json!({}))?;
                ensure!(
                    context["workspace"] == "Video"
                        && context["open_document"] == "v1-preview.fcproj"
                        && context["playhead_s"] == 1.5
                        && context["playhead_s"] == timeline["playhead_s"]
                        && context["selected_clips"] == timeline["selection"],
                    "The chat used stale timeline context."
                );
                let clip = timeline["video"][0]["items"][0]["clip"]
                    .as_u64()
                    .context("Missing first clip.")?;
                self.call(
                    out,
                    "video",
                    "video.trim",
                    json!({"clip":clip,"edge":"out","frames":-1}),
                )?;
                return say(out, "The timeline is ready for review.");
            }
            ensure!(
                message == "Add a lower third to v2" || message == "Add a lower third\nto v2",
                "Unexpected test question."
            );
            say(out, "Checking the ")?;
            say(out, "second cut.")?;
            let mut plan = self.call(out, project, "get_plan", json!({"id":"v2"}))?;
            plan["beats"][0]["motion_graphics"].as_array_mut().context("Missing layers.")?.push(
                json!({"kind":"lower_third","text":"A calmer morning","at_s":0.0,"duration_s":0.5}));
            let validation = self.call(out, project, "validate_plan", json!({"plan":plan}))?;
            let reply = self.call(
                out,
                project,
                "write_plan",
                json!({"validation_id":validation["validation_id"]}),
            );
            if reply.is_ok() {
                say(out, "Added the ")?;
                return say(out, "lower third.");
            }
            return say(out, "No edit was made.");
        }
        if prompt.starts_with("Translate caption lines for review.") {
            // Scripted Spanish transcript for the offline launch shoot.
            let info = self.call(out, "cutroom-project", "get_caption_lines", json!({}))?;
            ensure!(
                info["language"] == "es",
                "The scripted agent has a Spanish demo only."
            );
            let lines = info["lines"]
                .as_array()
                .context("Missing captions")?
                .iter()
                .map(|v| {
                    let text = v.as_str().context("Choose a caption.")?.to_uppercase();
                    Ok(match text.as_str() {
                        "MAKE SPACE FOR" => "Haz tiempo para",
                        "DEEP WORK." => "concentrarte.",
                        "WHERE DID YOUR" => "¿Adónde se fue",
                        "MORNING GO?" => "tu mañana?",
                        "MEET DAYLIGHT, YOUR" => "Descubre Daylight,",
                        "NEW PLANNER." => "tu nueva agenda.",
                        "PICK ONE IMPORTANT" => "Elige una tarea",
                        "TASK." => "importante.",
                        "TRY IT FREE" => "Pruébala gratis",
                        "TODAY." => "hoy.",
                        _ => bail!("The scripted agent only translates the sample project."),
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            self.call(
                out,
                "cutroom-project",
                "submit_caption_draft",
                json!({"lines":lines}),
            )?;
            return say(out, "The caption draft is ready for review.");
        }
        if let Some((_, tail)) = prompt.split_once("Requested task Comment(") {
            let id: u64 = tail
                .split_once(')')
                .context("Missing comment number.")?
                .0
                .parse()?;
            say(out, "Reviewing the note at the playhead.\n")?;
            let server = "cutroom-project";
            let comments = self.call(out, server, "get_comments", json!({}))?;
            let note = comments
                .as_array()
                .and_then(|a| a.iter().find(|v| v["id"] == id && v["resolved"] == false))
                .context("Choose an open comment.")?;
            self.call(out, server, "get_plan", json!({"id":note["version"]}))?;
            let revision = self.call(out, server, "suggest_edit", json!({"comment":id}))?;
            self.call(
                out,
                server,
                "validate_plan",
                json!({"plan":revision["plan"]}),
            )?;
            let diff = self.call(
                out,
                server,
                "resolve_comment",
                json!({"comment":id,"summary":revision["diff"]["summary"],"plan":revision["plan"]}),
            )?;
            return say(
                out,
                diff["summary"]
                    .as_str()
                    .context("Missing revision summary.")?,
            );
        }
        let all = prompt.contains("Requested task All.");
        for stage in SCRIPT {
            match stage {
                "index.scan" => {
                    say(out, "Checking the available shots and recorded speech.\n")?;
                    let summary = self.call(out, "cutroom-index", "summary", json!({}))?;
                    let coverage = self.call(out, "cutroom-index", "script_coverage", json!({}))?;
                    if all || prompt.contains("Requested task Storyboard.") {
                        if coverage.as_array().is_some_and(Vec::is_empty) {
                            self.call(out, "cutroom-project", "script_from_footage", json!({}))?;
                        }
                        self.call(out, "cutroom-project", "hooks", json!({}))?;
                        if let Some(gaps) = summary["missing"].as_array() {
                            for line in gaps {
                                self.call(
                                    out,
                                    "cutroom-project",
                                    "missing_shot_graphic",
                                    json!({"line":line}),
                                )?;
                            }
                        }
                    }
                    self.call(out, "cutroom-project", "get_brief", json!({}))?;
                }
                "project.plan" if all || prompt.contains("Requested task Storyboard.") => {
                    say(
                        out,
                        "Matching takes to script lines and arranging the storyboards.\n",
                    )?;
                    let plans = self.call(out, "cutroom-project", "plan_versions", json!({}))?;
                    for plan in plans.as_array().context("No stories available.")? {
                        self.call(
                            out,
                            "cutroom-project",
                            "validate_plan",
                            json!({"plan":plan}),
                        )?;
                        self.call(out, "cutroom-project", "write_plan", json!({"plan":plan}))?;
                    }
                    self.call(out, "cutroom-project", "list_plans", json!({}))?;
                }
                "render.export" => {
                    if all || prompt.contains("Requested task Preview.") {
                        say(
                            out,
                            "Rendering small previews so you can review the cuts.\n",
                        )?;
                        self.call(out, "cutroom-render", "preview", json!({}))?;
                        self.call(out, "cutroom-render", "job_status", json!({}))?;
                    }
                    if all || prompt.contains("Requested task Export.") {
                        say(
                            out,
                            "Mixing the sound and exporting full-resolution movies and covers.\n",
                        )?;
                        self.call(out, "cutroom-render", "export", json!({}))?;
                        let first =
                            self.call(out, "cutroom-project", "get_plan", json!({"id":"v1"}))?;
                        let graphics = first["beats"].as_array().is_some_and(|b| {
                            b.iter().any(|beat| {
                                beat["motion_graphics"]
                                    .as_array()
                                    .is_some_and(|items| !items.is_empty())
                            })
                        });
                        let sound = first.get("music").is_some()
                            || first["beats"].as_array().is_some_and(|b| {
                                b.iter().any(|beat| {
                                    beat["sfx"]
                                        .as_array()
                                        .is_some_and(|items| !items.is_empty())
                                })
                            });
                        for editor in ["video", "motion", "photo", "sound"] {
                            if !self.servers.contains_key(editor)
                                || (editor == "motion" && !graphics)
                                || (editor == "sound" && !sound)
                            {
                                continue;
                            }
                            // The live bridge is already bound to the user's document.
                            let open = format!("{editor}.open");
                            if self
                                .servers
                                .get(editor)
                                .is_some_and(|s| s.tools.contains(&open))
                            {
                                self.call(out, editor, &open, json!({"id":"v1"}))?;
                            }
                            self.call(out, editor, &format!("{editor}.inspect"), json!({}))?;
                        }
                    }
                }
                _ => {}
            }
        }
        say(out, "The requested edits are ready.")
    }
    fn handle(&mut self, message: &Value, out: &mut impl Write) -> Result<Value> {
        let params = &message["params"];
        Ok(match message["method"].as_str() {
            Some("initialize") => {
                json!({"protocolVersion":1,"agentCapabilities":{"loadSession":false,"mcpCapabilities":{"http":false,"sse":false}},"agentInfo":{"name":"mock-agent","version":env!("CARGO_PKG_VERSION")},"authMethods":[]})
            }
            Some("session/new") => {
                ensure!(
                    Path::new(params["cwd"].as_str().context("Missing project folder.")?)
                        .canonicalize()?
                        == std::env::current_dir()?.canonicalize()?,
                    "Agent launched in a different project."
                );
                let servers: Vec<Server> = serde_json::from_value(params["mcpServers"].clone())?;
                for spec in servers {
                    let client = Peer::launch(&spec)?;
                    self.servers.insert(spec.name, client);
                }
                json!({"sessionId":SESSION})
            }
            Some("session/prompt") => {
                ensure!(params["sessionId"] == SESSION, "Unknown session.");
                self.script(
                    out,
                    params["prompt"][0]["text"]
                        .as_str()
                        .context("Missing task description.")?,
                )?;
                json!({"stopReason":"end_turn"})
            }
            _ => bail!("Unknown ACP method."),
        })
    }
}
fn serve(mut input: impl BufRead, mut output: impl Write) -> Result<()> {
    let mut agent = Agent::default();
    while !input.fill_buf()?.is_empty() {
        let request = read_message(&mut input)?;
        let Some(id) = request.get("id") else {
            continue;
        };
        let response = match agent.handle(&request, &mut output) {
            Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
            Err(_) => {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"Check the MCP connection and try again."}})
            }
        };
        write_message(&mut output, &response)?;
    }
    Ok(())
}
fn main() {
    if serve(std::io::stdin().lock(), std::io::stdout().lock()).is_err() {
        eprintln!("The scripted session ended early. Reconnect the agent and retry.");
        std::process::exit(1);
    }
}
#[test]
fn order_respects_data_dependencies() {
    assert_eq!(SCRIPT.first(), Some(&"index.scan"));
    assert_eq!(SCRIPT.last(), Some(&"render.export"));
}
