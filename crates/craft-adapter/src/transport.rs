//! Blocking transports used on worker threads only. Metadata and stderr stay out of logs.
use crate::{
    App, ModuleHome,
    installation::{ModuleLease, Source},
    pins::pins,
};
use anyhow::{Context, Result, bail, ensure};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpStream},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

const MAX_MESSAGE: u64 = 96 * 1024 * 1024;
fn receive(reader: &mut impl BufRead) -> Result<Value> {
    let mut bytes = Vec::new();
    reader.take(MAX_MESSAGE).read_until(b'\n', &mut bytes)?;
    ensure!(
        bytes.last() == Some(&b'\n'),
        "The module disconnected or sent an oversized message. Restart it and retry."
    );
    Ok(serde_json::from_slice(&bytes)?)
}

pub struct Mcp {
    child: Child,
    _lease: Option<crate::installation::ModuleLease>,
    input: ChildStdin,
    output: Receiver<Result<Value>>,
    next_id: u64,
}

impl Mcp {
    pub fn headless(app: App, root: &Path) -> Result<Self> {
        Self::start(app, app.headless_args(&root.canonicalize()?), None)
    }
    pub fn bridge(endpoint: &Endpoint, root: &Path) -> Result<Self> {
        let app = endpoint.app;
        if app.needs_editor_check() {
            endpoint
                .session(Duration::from_secs(5))?
                .execute(crate::Intent::UiInspect)?;
        }
        let mut args: Vec<OsString> = vec!["mcp".into()];
        match app {
            App::Sound => args.extend(["--connect".into(), endpoint.port.to_string().into()]),
            App::Vector => args.extend([
                "--connect".into(),
                format!("127.0.0.1:{}", endpoint.port).into(),
            ]),
            App::Video | App::Photo => args.extend([
                "--bridge".into(),
                format!("127.0.0.1:{}", endpoint.port).into(),
            ]),
            App::Motion | App::Animation => {
                args.extend(["--bridge".into(), endpoint.port.to_string().into()])
            }
        }
        if app == App::Animation {
            args.extend(app.headless_args(&root.canonicalize()?).into_iter().skip(1));
        }
        Self::start(app, args, Some(endpoint))
    }
    fn start(app: App, args: Vec<OsString>, endpoint: Option<&Endpoint>) -> Result<Self> {
        let lease = app.lease()?;
        Self::launch(&app.cli(), args, endpoint, app, Some(lease))
    }
    pub(crate) fn probe(app: App, cli: &Path, root: &Path) -> Result<Self> {
        Self::launch(cli, app.headless_args(root), None, app, None)
    }
    fn launch(
        cli: &Path,
        args: Vec<OsString>,
        endpoint: Option<&Endpoint>,
        app: App,
        lease: Option<crate::installation::ModuleLease>,
    ) -> Result<Self> {
        let mut cmd = project::worker_command(cli);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(endpoint) = endpoint {
            endpoint.authorize(&mut cmd);
        }
        let mut child = cmd.spawn().with_context(|| {
            format!("Could not start {app:?}. Install its command-line tools and try again.")
        })?;
        let input = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, output) = mpsc::sync_channel(8);
        thread::spawn(move || {
            loop {
                let result = receive(&mut reader);
                let failed = result.is_err();
                if tx.send(result).is_err() || failed {
                    break;
                }
            }
        });
        let mut m = Self {
            child,
            _lease: lease,
            input,
            output,
            next_id: 1,
        };
        m.rpc("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":env!("CARGO_PKG_NAME"),"version":env!("CARGO_PKG_VERSION")}}))?;
        m.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        Ok(m)
    }

    fn send(&mut self, v: Value) -> Result<()> {
        serde_json::to_writer(&mut self.input, &v)?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        Ok(())
    }
    fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.rpc_with_progress(method, params, &mut |_| Ok(()))
    }
    fn rpc_with_progress(
        &mut self,
        method: &str,
        params: Value,
        event: &mut dyn FnMut(Option<&Value>) -> Result<()>,
    ) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params,"id":id}))?;
        let started = Instant::now();
        let timeout = if method == "initialize" {
            Duration::from_secs(30)
        } else {
            Duration::from_secs(60 * 60)
        };
        loop {
            if started.elapsed() > timeout {
                let _ = self.child.kill();
                bail!("The module stopped responding. Restart it and retry.")
            }
            let reply = match self.output.recv_timeout(Duration::from_millis(100)) {
                Ok(r) => r?,
                Err(mpsc::RecvTimeoutError::Timeout) => Value::Null,
                Err(_) => bail!("The module closed. Reopen it and retry."),
            };
            if reply["id"] == id && reply.get("method").is_none() {
                if let Some(err) = reply.get("error") {
                    bail!("MCP {method}: {}", err["message"]);
                }
                return reply.get("result").cloned().context("Missing module reply");
            }
            if let Some(req_id) = reply.get("id") {
                self.send(json!({"jsonrpc":"2.0","id":req_id,"error":{"code":-32601,"message":"Client capability unavailable"}}))?;
            }
            let progress =
                (reply["method"] == "notifications/progress").then_some(&reply["params"]);
            if let Err(error) = event(progress) {
                let _=self.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}}));
                let _ = self.child.kill();
                return Err(error);
            }
        }
    }
    pub fn tools(&mut self) -> Result<Vec<Value>> {
        let mut tools = vec![];
        let mut params = json!({});
        loop {
            let response = self.rpc("tools/list", params)?;
            tools.extend_from_slice(
                response["tools"]
                    .as_array()
                    .context("Expected a list of tools")?,
            );
            if let Some(cursor) = response["nextCursor"].as_str() {
                params = json!({"cursor":cursor})
            } else {
                return Ok(tools);
            }
        }
    }

    pub(crate) fn call(
        &mut self,
        name: &str,
        args: Value,
        event: &mut dyn FnMut(Option<&Value>) -> Result<()>,
    ) -> Result<Value> {
        let result = self.rpc_with_progress(
            "tools/call",
            json!({"name":name,"arguments":args,"_meta":{"progressToken":self.next_id}}),
            event,
        )?;
        decode_tool(result)
    }
}

fn decode_tool(result: Value) -> Result<Value> {
    let text = result["content"][0]["text"].as_str().unwrap_or("");
    if result["isError"] == true {
        bail!(
            "Module rejected request: {}",
            text.chars().take(512).collect::<String>()
        )
    }
    if let Some(value) = result.get("structuredContent") {
        return Ok(value.clone());
    }
    if !text.is_empty() {
        return Ok(serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.into())));
    }
    Ok(result)
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Only passed to the matching local app and its bridge, never serialized or formatted.
#[derive(Clone)]
pub struct Endpoint {
    pub app: App,
    pub port: u16,
    secret: String,
}
fn nonce() -> Result<String> {
    let mut data = [0u8; 32];
    getrandom::fill(&mut data)
        .map_err(|_| anyhow::anyhow!("Could not start a private session. Retry the launch."))?;
    Ok(hex::encode(data))
}
impl Endpoint {
    pub fn new(app: App, port: u16) -> Result<Self> {
        Ok(Self {
            app,
            port,
            secret: nonce()?,
        })
    }
    fn authorize(&self, cmd: &mut Command) {
        if matches!(
            self.app,
            App::Video | App::Photo | App::Animation | App::Vector
        ) {
            cmd.env(
                format!("{}_CONTROL_TOKEN", self.app.slug().to_uppercase()),
                &self.secret,
            );
        }
    }
    pub fn desktop(&self, path: &Path) -> Command {
        let mut cmd = Command::new(path);
        cmd.arg("--control").arg(self.port.to_string());
        self.authorize(&mut cmd);
        cmd
    }
    /// Launch a project using each desktop's documented startup flags. Recovery
    /// journals and version choices are private to this editor and project.
    /// Keep the returned lease until the child exits.
    pub fn editor(
        &self,
        home: &ModuleHome,
        root: &Path,
        profile: &Path,
        document: Option<&Path>,
        recovery: bool,
        checking: bool,
    ) -> Result<(Command, ModuleLease)> {
        let (lease, source) = home.leased_source(self.app)?;
        let binary = home
            .binary(self.app, &source, false)
            .filter(|p| p.is_file())
            .context("Install the editor in Editors and try again.")?
            .canonicalize()?;
        let tag = match source {
            Source::Bundled => pins().modules[self.app.id()].tag.clone(),
            Source::Managed(label) => {
                let mut version = semver::Version::parse(&label)
                    .context("Repair the editor in Editors and try again.")?;
                version.build = semver::BuildMetadata::EMPTY;
                format!("v{version}")
            }
            Source::Removed => bail!("Reinstall the editor in Editors and try again."),
        };
        // The public launcher file makes the desktop defer to the signed
        // catalog. Never read or change a standalone launcher's version file.
        let versions = profile.canonicalize()?.join("cutroom-versions.json");
        project::save_json(
            &versions,
            &json!({"apps":{(self.app.slug()):{"Pinned":tag}}}),
        )
        .context("Could not save the editor version. Check the profile folder and retry.")?;
        let mut cmd = self.desktop(&binary);
        cmd.env("CRAFT_VERSIONS_FILE", versions);
        cmd.current_dir(root);
        match self.app {
            App::Video => {
                cmd.arg("--data-dir").arg(profile).arg(if recovery {
                    "--recover"
                } else {
                    "--no-recover"
                });
                if document.is_none() {
                    cmd.arg(if checking { "--demo" } else { "--empty" });
                }
            }
            App::Photo | App::Vector => {
                cmd.arg("--new-instance")
                    .arg("--automation-read-root")
                    .arg(root)
                    .arg("--automation-write-root")
                    .arg(root);
            }
            App::Sound if checking => {
                cmd.arg("--no-audio");
            }
            App::Animation => {
                // The animation app puts a private control file in its profile.
                cmd.env(
                    if cfg!(windows) {
                        "APPDATA"
                    } else if cfg!(target_os = "macos") {
                        "HOME"
                    } else {
                        "XDG_CONFIG_HOME"
                    },
                    profile,
                );
            }
            _ => (),
        }
        cmd.env(
            format!("{}_CONFIG_DIR", self.app.slug().to_uppercase()),
            profile,
        );
        if let Some(doc) = document {
            cmd.arg(doc);
        }
        Ok((cmd, lease))
    }
    /// A private desktop which was started via this endpoint. Vector's
    /// optional authenticated mode and Photo use the same challenge protocol.
    pub fn session(&self, timeout: Duration) -> Result<crate::Session> {
        let mut control = self.connect(timeout)?;
        if self.app == App::Vector {
            control.authenticate_challenge()?;
        }
        Ok(crate::Session::live(control))
    }
    pub fn connect(&self, timeout: Duration) -> Result<Control> {
        let socket = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, self.port).into(), timeout)?;
        socket.set_read_timeout(Some(timeout))?;
        socket.set_write_timeout(Some(timeout))?;
        socket.set_nodelay(true)?;
        let mut channel = Control {
            endpoint: self.clone(),
            reader: BufReader::new(socket),
            id: 0,
        };
        if self.app == App::Photo {
            channel.authenticate_challenge()?
        }
        Ok(channel)
    }
}
pub struct Control {
    endpoint: Endpoint,
    reader: BufReader<TcpStream>,
    id: u64,
}
impl Control {
    pub fn app(&self) -> App {
        self.endpoint.app
    }
    fn authenticate_challenge(&mut self) -> Result<()> {
        let client = nonce()?;
        let challenge = self.request("auth.challenge", json!({"clientNonce":client}))?;
        let server = challenge["serverNonce"]
            .as_str()
            .context("Missing handshake")?;
        ensure!(
            server.len() == 64 && server.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid server nonce"
        );
        let proof = |label: &str| {
            let mut h = Hmac::<Sha256>::new_from_slice(self.endpoint.secret.as_bytes()).unwrap();
            h.update(format!("photocraft-control-v1 {label}\n{client}\n{server}").as_bytes());
            h
        };
        proof("server")
            .verify_slice(&hex::decode(
                challenge["serverProof"].as_str().unwrap_or(""),
            )?)
            .map_err(|_| {
                anyhow::anyhow!("The editor could not authenticate. Restart the module.")
            })?;
        let client_proof = hex::encode(proof("client").finalize().into_bytes());
        ensure!(
            self.request("auth", json!({"proof":client_proof}))?["authenticated"] == true,
            "Module authentication failed"
        );
        Ok(())
    }
    pub(crate) fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        let mut req = json!({"id":self.id,"method":method,"params":params});
        if matches!(self.endpoint.app, App::Video | App::Animation) {
            req["token"] = json!(self.endpoint.secret);
        }
        let writer = self.reader.get_mut();
        serde_json::to_writer(&mut *writer, &req)?;
        writer.write_all(b"\n")?;
        let reply = receive(&mut self.reader)?;
        ensure!(reply["id"] == self.id, "Mismatched control reply");
        if reply["ok"] != true {
            bail!("Control request {method} was refused. Check the active document and retry.")
        }
        Ok(reply["result"].clone())
    }
    pub(crate) fn engine(&mut self, id: &str, params: Value) -> Result<Value> {
        if self.app() == App::Animation {
            return decode_tool(self.request(
                "tools.call",
                json!({"name":"anicraft_run","arguments":{"command":id,"params":params}}),
            )?);
        }
        self.request("engine.execute", json!({"command":id,"params":params}))
    }
}
