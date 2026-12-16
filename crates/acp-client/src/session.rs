use crate::{ACP_VERSION, Agent};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub name: String,
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<Variable>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
}
impl Server {
    pub fn launch_command(&self) -> std::process::Command {
        let mut command = project::worker_command(&self.command);
        command
            .args(&self.args)
            .envs(self.env.iter().map(|v| (&v.name, &v.value)));
        command
    }
    pub fn stdio(name: &str, command: PathBuf, args: Vec<String>) -> Self {
        Self {
            name: name.into(),
            command,
            args,
            env: vec![],
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Connected(String),
    Message(String),
    Tool { title: String, status: String },
    Permission { title: String, kind: String },
    Finished(String),
}
/// Only these fixed messages may cross the UI boundary. ACP diagnostics can
/// include private server output, command lines and account information.
#[derive(Clone, Copy, Debug)]
pub struct AgentProblem(pub(crate) &'static str);
impl std::fmt::Display for AgentProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for AgentProblem {}
impl AgentProblem {
    fn from_response(err: &Value) -> Self {
        let lower = err.to_string().to_ascii_lowercase();
        let contains = |phrases: &[&str]| phrases.iter().any(|s| lower.contains(s));
        Self(
            if contains(&[
                "rate limit",
                "usage limit",
                "too many requests",
                "rate_limit",
                "quota",
                "credit",
                "429",
            ]) {
                "The agent reached its usage limit. Try again later, choose another agent or use offline auto-edit."
            } else if contains(&[
                "network",
                "timeout",
                "timed out",
                "disconnected",
                "connection",
                "stream closed",
                "unavailable",
                "503",
            ]) {
                "The agent lost its connection. Check the network and try again."
            } else if contains(&["schema", "invalid tool", "mcp server", "function name"]) {
                "The agent could not load its editing tools. Update its adapter and retry."
            } else if matches!(err["code"].as_i64(), Some(-32000 | -32001))
                || contains(&[
                    "not logged in",
                    "unauthorized",
                    "authenticate",
                    "authentication required",
                    "login",
                    "sign in",
                    "401",
                ])
            {
                "The agent needs a login. Open Choose an agent and check the connection for sign-in instructions."
            } else {
                "The agent declined this task. Check the selected model and adapter, then retry."
            },
        )
    }
}

#[derive(Default, Clone)]
pub struct Stop {
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
}
impl Stop {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub fn pause(&self, paused: bool) {
        self.pause.store(paused, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
    pub fn paused(&self) -> bool {
        self.pause.load(Ordering::Acquire)
    }
}
#[derive(Debug, Default, Copy, Clone)]
pub enum Version {
    #[default]
    V1,
    #[cfg(feature = "draft-v2")]
    DraftV2,
}
impl Version {
    fn number(self) -> u32 {
        match self {
            Self::V1 => ACP_VERSION,
            #[cfg(feature = "draft-v2")]
            Self::DraftV2 => 2,
        }
    }
}

pub struct Task<'a> {
    pub project: &'a Path,
    pub agent: &'a Agent,
    pub servers: &'a [Server],
    pub prompt: &'a str,
}
#[derive(Clone, Default)]
pub struct Manager {
    pub stop: Stop,
    pub version: Version,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Completed {
    pub stop_reason: String,
    pub calls: usize,
}
struct Process {
    child: Child,
    input: ChildStdin,
    output: Receiver<Result<Value>>,
    calls: usize,
}
impl Drop for Process {
    fn drop(&mut self) {
        // Each agent has a private process group containing its stdio servers.
        // Never signal a shared terminal or an unrelated session.
        #[cfg(unix)]
        {
            let id = self.child.id();
            if id > 1 && id < i32::MAX as u32 {
                // SAFETY: this is our unreaped child, started as its own process group.
                unsafe {
                    libc::kill(-(id as i32), libc::SIGTERM);
                }
            }
        }
        #[cfg(windows)]
        {
            let _ = project::worker_command("taskkill")
                .args(["/T", "/F", "/PID", &self.child.id().to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
pub fn read_message(reader: &mut impl BufRead) -> Result<Value> {
    let mut bytes = Vec::new();
    reader
        .take(16 * 1024 * 1024)
        .read_until(b'\n', &mut bytes)?;
    ensure!(
        bytes.last() == Some(&b'\n'),
        "Agent disconnected or sent a message too large to read."
    );
    Ok(serde_json::from_slice(&bytes)?)
}
pub fn write_message(writer: &mut impl Write, msg: &Value) -> Result<()> {
    serde_json::to_writer(&mut *writer, msg)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}
impl Process {
    fn launch(agent: &Agent, cwd: &Path) -> Result<Self> {
        let mut cmd = crate::search::command(&agent.command);
        cmd.current_dir(cwd)
            .args(&agent.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd
            .spawn()
            .context("Could not launch the agent. Install its ACP adapter and sign in.")?;
        let input = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, output) = mpsc::sync_channel(32);
        thread::spawn(move || {
            loop {
                let msg = read_message(&mut reader);
                let invalid = msg.is_err();
                if tx.send(msg).is_err() || invalid {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            output,
            calls: 0,
        })
    }
    fn exchange(
        &mut self,
        request: Value,
        stop: &Stop,
        notify: &mut impl FnMut(Event) -> bool,
        allowed: &[Server],
    ) -> Result<Value> {
        let id = &request["id"];
        let session = &request["params"]["sessionId"];
        write_message(&mut self.input, &request)?;
        let mut last = Instant::now();
        let limit = if request["method"] == "session/prompt" {
            Duration::from_secs(60 * 60)
        } else {
            Duration::from_secs(120)
        };
        loop {
            if stop.cancelled() {
                if !session.is_null() {
                    let _ = write_message(
                        &mut self.input,
                        &json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":session}}),
                    );
                }
                bail!("Agent task stopped. Your saved edits are still available.")
            }
            if stop.paused() {
                thread::park_timeout(Duration::from_millis(80));
                last = Instant::now();
                continue;
            }
            ensure!(
                last.elapsed() < limit,
                "The agent stopped responding. Restart the session and retry."
            );
            let message = match self.output.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => v?,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!("Agent disconnected. Restart the session."),
            };
            last = Instant::now();
            if &message["id"] == id && message.get("method").is_none() {
                if let Some(err) = message.get("error") {
                    return Err(AgentProblem::from_response(err).into());
                }
                return message
                    .get("result")
                    .cloned()
                    .context("The agent returned no result. Retry the task.");
            }
            let params = &message["params"];
            let same = session.is_null() || session == &params["sessionId"];
            match message["method"].as_str() {
                Some("session/update") if same => {
                    let u = &params["update"];
                    let event = match u["sessionUpdate"].as_str() {
                        Some("agent_message_chunk") if u["content"]["type"] == "text" => {
                            Some(Event::Message(
                                u["content"]["text"].as_str().unwrap_or_default().into(),
                            ))
                        }
                        Some("tool_call" | "tool_call_update") => {
                            if u["sessionUpdate"] == "tool_call" {
                                self.calls += 1;
                            }
                            Some(Event::Tool {
                                title: u["title"].as_str().unwrap_or("Working").into(),
                                status: u["status"].as_str().unwrap_or("in_progress").into(),
                            })
                        }
                        _ => None,
                    };
                    if let Some(event) = event {
                        notify(event);
                    }
                }
                Some("session/request_permission") if !session.is_null() && same => {
                    let decision = permission(params, allowed, notify);
                    write_message(
                        &mut self.input,
                        &json!({"jsonrpc":"2.0","id":message["id"],"result":{"outcome":decision}}),
                    )?;
                }
                _ if message.get("id").is_some() => {
                    write_message(
                        &mut self.input,
                        &json!({"jsonrpc":"2.0","id":message["id"],"error":{"code":-32601,"message":"Use the project MCP tools."}}),
                    )?;
                }
                _ => {}
            }
        }
    }
}
/// The display title can be localized. Claude Code, for example, displays
/// "cutroom-project: get_plan" and puts the actual MCP name in two fields.
/// All supplied identities must agree. Older adapters only send a title.
fn session_tool(call: &Value, servers: &[Server]) -> bool {
    let meta = &call["_meta"];
    let claude = &meta["claudeCode"];
    let mut names = [
        call.get("name"),
        meta.get("toolName"),
        claude.get("toolName"),
    ]
    .into_iter()
    .flatten();
    let Some(tool) = names.next().unwrap_or(&call["title"]).as_str() else {
        return false;
    };
    if names.any(|v| v.as_str() != Some(tool)) {
        return false;
    }
    servers.iter().any(|server| {
        // A same-named server from the user's global or project config
        // doesn't belong to Cutroom's dynamically attached tool set.
        if let Some(origin) = claude.get("mcpServer")
            && (origin["name"] != server.name || origin["source"] != "dynamic")
        {
            return false;
        }
        tool.strip_prefix(&format!("mcp__{}__", server.name))
            .is_some_and(|v| {
                !v.is_empty()
                    && v.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            })
    })
}

fn permission(params: &Value, servers: &[Server], notify: &mut impl FnMut(Event) -> bool) -> Value {
    let call = &params["toolCall"];
    let title = call["title"].as_str().unwrap_or("Agent action");
    let kind = call["kind"].as_str().unwrap_or("other");
    // Allowing one MCP invocation never bypasses its server-side grant
    // or the host's separate approval for a mutation.
    let scoped = session_tool(call, servers);
    let allowed = scoped && !matches!(kind, "delete" | "execute" | "move")
        || notify(Event::Permission {
            title: title.into(),
            kind: kind.into(),
        });
    let wanted = if allowed { "allow_once" } else { "reject_once" };
    if let Some(choice) = params["options"]
        .as_array()
        .and_then(|o| o.iter().find(|o| o["kind"] == wanted))
    {
        json!({"outcome":"selected","optionId":choice["optionId"]})
    } else {
        json!({"outcome":"cancelled"})
    }
}
/// The adapter handshake does not open a project or submit a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub protocol: u32,
    pub version: Option<semver::Version>,
    pub signed_in: Option<bool>,
    /// A command for the managed CLI when the user has no CLI on PATH.
    pub companion_login: Option<String>,
}

impl Manager {
    fn initialize(
        &self,
        agent: &mut Process,
        notify: &mut impl FnMut(Event) -> bool,
        servers: &[Server],
    ) -> Result<Value> {
        let version = self.version.number();
        let init = agent.exchange(json!({
            "jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{
                "protocolVersion":version,
                "clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false},
                "clientInfo":{"name":project::BRAND.name,"version":env!("CARGO_PKG_VERSION")}
            }
        }),&self.stop,notify,servers)?;
        ensure!(
            init["protocolVersion"] == version,
            "Install an agent that supports this ACP version."
        );
        Ok(init)
    }
    pub fn check_connection(&self, detected: &crate::Detected) -> Result<Connection> {
        let adapter = detected
            .adapter
            .as_ref()
            .context("Install the ACP adapter before testing it.")?;
        let _lease = crate::registry::session_lease(&adapter.id)?;
        let cwd = tempfile::tempdir()?;
        let info = {
            let mut child = Process::launch(adapter, cwd.path())?;
            self.initialize(&mut child, &mut |_| false, &[])?
        };
        let version = info["agentInfo"]["version"]
            .as_str()
            .and_then(|s| semver::Version::parse(s).ok());
        let (signed_in, companion_login) = crate::registry::check_login(detected);
        Ok(Connection {
            protocol: self.version.number(),
            version,
            signed_in,
            companion_login,
        })
    }

    fn start_session(
        &self,
        adapter: &Agent,
        project: &Path,
        servers: &[Server],
        notify: &mut impl FnMut(Event) -> bool,
    ) -> Result<(std::fs::File, Process, String)> {
        ensure!(
            !servers.is_empty()
                && servers
                    .iter()
                    .all(|s| s.command.is_absolute() && s.env.is_empty()),
            "Configure the project's local tool servers."
        );
        let lease = crate::registry::session_lease(&adapter.id)?;
        let cwd = project.canonicalize()?;
        let mut agent = Process::launch(adapter, &cwd)?;
        self.initialize(&mut agent, notify, servers)?;
        notify(Event::Connected(adapter.name.clone()));
        let new=agent.exchange(json!({"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":cwd,"mcpServers":servers}}),&self.stop,notify,servers)?;
        let id = new["sessionId"]
            .as_str()
            .context("The agent could not start a session. Check its login.")?;
        Ok((lease, agent, id.to_owned()))
    }

    /// Start a temporary, prompt-free session. Keep the transport alive until
    /// the caller observes the adapter listing its supplied MCP services.
    pub fn check_tools<T>(
        &self,
        adapter: &Agent,
        servers: &[Server],
        observe: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let cwd = tempfile::tempdir()?;
        let _session = self.start_session(adapter, cwd.path(), servers, &mut |_| false)?;
        observe()
    }

    pub fn run(&self, task: Task<'_>, mut notify: impl FnMut(Event) -> bool) -> Result<Completed> {
        let (_lease, mut agent, id) =
            self.start_session(task.agent, task.project, task.servers, &mut notify)?;
        let response=agent.exchange(json!({"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":id,"prompt":[{"type":"text","text":task.prompt}]}}),&self.stop,&mut notify,task.servers)?;
        let reason = response["stopReason"]
            .as_str()
            .context("Agent session ended unexpectedly.")?
            .to_owned();
        notify(Event::Finished(reason.clone()));
        ensure!(
            reason == "end_turn",
            "The agent stopped early. Review the storyboard and resume."
        );
        Ok(Completed {
            stop_reason: reason,
            calls: agent.calls,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_diagnostics_become_specific_safe_guidance() {
        for (message, phrase) in [
            ("429 quota", "usage limit"),
            ("disconnected", "network"),
            ("invalid tool schema", "editing tools"),
            ("not logged in", "login"),
            ("Authentication required", "login"),
            ("unexpected", "adapter"),
        ] {
            let problem =
                AgentProblem::from_response(&json!({"message":message,"data":"private details"}));
            assert!(problem.0.contains(phrase));
            assert!(!problem.0.contains("private details"));
        }
    }

    #[test]
    fn claude_permissions_bind_the_structured_tool_to_the_dynamic_session_server() {
        let servers = vec![Server::stdio("cutroom-project", "/mcp".into(), vec![])];
        let tool = "mcp__cutroom-project__get_plan";
        let call = json!({
            "name":tool, "kind":"other", "title":"cutroom-project: get_plan",
            "_meta":{"claudeCode":{"toolName":tool,
                "mcpServer":{"name":"cutroom-project","source":"dynamic"}}}
        });
        let check = |call: Value| {
            let request = json!({"toolCall":call, "options":[
                {"optionId":"no","kind":"reject_once"},
                {"optionId":"yes","kind":"allow_once"},
                {"optionId":"always","kind":"allow_always"}
            ]});
            permission(&request, &servers, &mut |_| false)["optionId"].clone()
        };
        assert_eq!(check(call.clone()), "yes");
        assert_eq!(check(json!({"name":tool})), "yes");
        assert_eq!(
            check(json!({"_meta":{"claudeCode":{"toolName":tool}}})),
            "yes"
        );
        assert_eq!(check(json!({"_meta":{"toolName":tool}})), "yes");
        for (path, value) in [
            ("/name", "Bash"),
            ("/kind", "execute"),
            ("/_meta/claudeCode/toolName", "mcp__video__video.move"),
            ("/_meta/claudeCode/mcpServer/name", "elsewhere"),
            ("/_meta/claudeCode/mcpServer/source", "project"),
        ] {
            let mut invalid = call.clone();
            *invalid.pointer_mut(path).unwrap() = json!(value);
            assert_eq!(check(invalid), "no");
        }
        assert_eq!(check(json!({"title":tool,"name":null})), "no");
        assert_eq!(check(json!({"title":tool,"name":"Bash"})), "no");
        assert_eq!(check(json!({"title":"cutroom-project: get_plan"})), "no");
    }

    #[test]
    fn permissions_are_session_scoped_and_never_allow_permanently() {
        let servers = vec![Server::stdio(
            "cutroom-project",
            "/local/mcp".into(),
            vec![],
        )];
        let check = |name: &str, kind: &str, allow: bool| {
            let params = json!({"toolCall":{"title":name,"kind":kind},"options":[{"kind":"allow_always","optionId":"permanent"},{"kind":"reject_once","optionId":"deny"},{"kind":"allow_once","optionId":"once"}]});
            permission(&params, &servers, &mut |_| allow)
        };
        assert_eq!(
            check("mcp__cutroom-project__write_plan", "edit", false)["optionId"],
            "once"
        );
        for name in [
            "file.replace",
            "mcp__another__write_plan",
            "Terminal",
            "mcp__cutroom-project__file/delete",
        ] {
            assert_eq!(check(name, "edit", false)["optionId"], "deny");
        }
        assert_eq!(
            check("mcp__cutroom-project__write_plan", "delete", false)["optionId"],
            "deny"
        );
        assert_eq!(
            check("Review external action", "move", true)["optionId"],
            "once"
        );
        assert_eq!(
            permission(&json!({"options":[]}), &servers, &mut |_| true)["outcome"],
            "cancelled"
        );
    }
    #[test]
    fn transport_preserves_message_boundaries_and_rejects_truncation() -> Result<()> {
        let mut data = vec![];
        for s in ["first\nnext", "Δ"] {
            write_message(&mut data, &json!({"value":s}))?;
        }
        let mut input = &data[..];
        assert_eq!(read_message(&mut input)?["value"], "first\nnext");
        assert_eq!(read_message(&mut input)?["value"], "Δ");
        assert!(read_message(&mut &b"{\"a\":1}"[..]).is_err());
        Ok(())
    }
    #[test]
    fn stopping_one_task_leaves_the_next_usable() {
        let manager = Manager::default();
        let stop = manager.stop.clone();
        stop.pause(true);
        assert!(manager.stop.paused());
        stop.cancel();
        assert!(manager.stop.cancelled());
        assert!(!Manager::default().stop.cancelled());
        assert_eq!(manager.version.number(), 1);
        #[cfg(feature = "draft-v2")]
        assert_eq!(Version::DraftV2.number(), 2);
    }
}
