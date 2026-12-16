//! Evidence from the public control channel, together with physical window
//! acknowledgments. The check mutates only its freshly generated test project.
use crate::app::Studio;
use anyhow::{Context, Result, ensure};
use craft_adapter::{Endpoint, Intent::*, Session};
use craft_host::{Pane, Phase};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
    Open,
    Moved,
    Resized,
    Hidden,
    Restored,
    Crash,
    Crashed,
    Recovered,
    CancelSave,
}
#[derive(Default)]
pub struct Checks {
    pub results: Vec<Value>,
    pending: Option<mpsc::Receiver<Result<Value>>>,
    previous: Option<Pane>,
    original_pid: Option<u32>,
    pub switch: Option<Instant>,
}
impl Checks {
    pub fn tick(
        &mut self,
        step: Check,
        dir: &Path,
        studio: &Studio,
        elapsed: Duration,
    ) -> Result<bool> {
        use Check::*;
        ensure!(
            elapsed < Duration::from_secs(55),
            "Window did not reach {step:?}."
        );
        let Some(editor) = studio.editors.tabs.get(&1) else {
            return Ok(false);
        };
        let state = editor.status();
        if step == Crashed {
            return Ok(state.phase == Phase::Failed);
        }
        if step == Crash {
            let sequence = self
                .results
                .last()
                .and_then(|r| r["sequence"].as_u64())
                .context("Missing journal sequence")?;
            if state.sequence != Some(sequence) {
                return Ok(false);
            }
            editor.crash_check()?;
            return Ok(true);
        }
        ensure!(
            !matches!(state.phase, Phase::Failed | Phase::Missing),
            "Video is unavailable at {step:?}."
        );
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(value) => {
                    self.pending = None;
                    self.results.push(value?);
                    return Ok(true);
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(_) => anyhow::bail!("Window check disconnected."),
            }
        }
        if state.phase != Phase::Ready {
            return Ok(false);
        }
        let Some(window) = state.window else {
            return Ok(false);
        };
        let pane = editor.pane();
        if !pane.matches(&window) || pane.visible == (step == Hidden) {
            return Ok(false);
        }
        let pid = state.pid.context("Missing process.")?;
        if step == Open {
            self.original_pid = Some(pid);
        }
        ensure!(
            (Some(pid) == self.original_pid) != matches!(step, Recovered | CancelSave),
            "Unexpected editor process change."
        );
        if let Some(prev) = self.previous {
            if step == Moved && pane.position == prev.position {
                return Ok(false);
            }
            if step == Resized && pane.size == prev.size {
                return Ok(false);
            }
        }
        let warm_ms = if step == Restored {
            self.switch
                .take()
                .map(|s| s.elapsed().as_secs_f64() * 1000.)
        } else {
            None
        };
        self.previous = Some(pane);
        let mut record = json!({"check":format!("{step:?}"),"pane":pane,"window":window,"pid":pid,
            "health_checks":state.checks,"warm_ms":warm_ms});
        if step == Hidden || step == Moved {
            self.results.push(record);
            return Ok(true);
        }
        let endpoint = state.endpoint.context("No editor connection.")?;
        let output = dir.to_owned();
        let root = editor.launch.root.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let result = exercise(step, &endpoint, &root, &output, &mut record).map(|()| record);
            let _ = tx.send(result);
        });
        Ok(false)
    }
}

fn until(mut read: impl FnMut() -> Result<bool>) -> Result<()> {
    let start = Instant::now();
    while !read()? {
        ensure!(
            start.elapsed() < Duration::from_secs(12),
            "No response to the editor action."
        );
        std::thread::sleep(Duration::from_millis(30));
    }
    Ok(())
}
fn exercise(
    step: Check,
    endpoint: &Endpoint,
    root: &Path,
    output: &Path,
    proof: &mut Value,
) -> Result<()> {
    use Check::*;
    let mut session = endpoint.session(Duration::from_secs(12))?;
    let query = |s: &mut Session| s.execute(UiInspect);
    let mut state = query(&mut session)?;
    let bounds = &proof["window"]["size"];
    let scale = proof["window"]["scale"]
        .as_f64()
        .context("Missing display scale.")?;
    until(|| {
        state = query(&mut session)?;
        Ok((0..2).all(|i| {
            (state["window"][i].as_f64().unwrap_or(0.) * scale - bounds[i].as_f64().unwrap_or(-10.))
                .abs()
                < 2.1
        }))
    })?;
    proof["size_points"] = state["window"].clone();
    if step == CancelSave {
        let has_cancel = |session: &mut Session| -> Result<bool> {
            let controls = session.execute(Elements("quit."))?;
            Ok(controls.as_array().is_some_and(|buttons| {
                buttons
                    .iter()
                    .any(|w| w["id"] == "quit.cancel" && w["enabled"] == true)
            }))
        };
        until(|| has_cancel(&mut session))?;
        session.execute(Screenshot(&output.join("video-save-prompt.png")))?;
        session.execute(Click("quit.cancel"))?;
        until(|| Ok(!has_cancel(&mut session)?))?;
        ensure!(
            session.execute(Inspect)?["dirty"] == true
                && session
                    .execute(Timeline)?
                    .to_string()
                    .contains("Recovery proof"),
            "Cancelling Video's save decision lost the recovered edit."
        );
        proof["cancelled_save"] = json!(true);
    }
    let tools = session.execute(Elements("tools."))?;
    let razor = tools
        .as_array()
        .and_then(|a| {
            a.iter()
                .find(|w| w["id"] == "tools.Razor" && w["enabled"] == true)
        })
        .context("Razor tool missing.")?;
    proof["widget"] = razor["label"].clone();
    proof["tool"] = state["ui"]["tool"].clone();
    ensure!(
        state["control"]["listening"] == true && state["activeSequence"].is_number(),
        "No active sequence."
    );
    if step == Open {
        ensure!(state["ui"]["tool"] == "Selection", "Expected Selection.");
        // Connect the real bridge to the visible editor as well as control.
        let mut bridge = Session::bridge(endpoint, root)?;
        ensure!(
            bridge.execute(Inspect)?["activeSequence"] == state["activeSequence"],
            "Bridge project differs from the editor."
        );
        proof["bridge"] = json!(true);
        session.execute(Click("tools.Razor"))?;
        until(|| Ok(query(&mut session)?["ui"]["tool"] == "Razor"))?;
        proof["clicked"] = query(&mut session)?["ui"]["tool"].clone();
        session.execute(Key("V"))?;
        until(|| Ok(query(&mut session)?["ui"]["tool"] == "Selection"))?;
        proof["key"] = query(&mut session)?["ui"]["tool"].clone();
        session.execute(Key("C"))?;
        until(|| Ok(query(&mut session)?["ui"]["tool"] == "Razor"))?;
    }
    if matches!(step, Open | Resized) {
        if step == Open {
            session.execute(Seek(1.5))?;
        }
        let timeline = session.execute(Timeline)?;
        proof["playhead"] = timeline["playhead_s"].clone();
        proof["opening_frames"] = timeline["video"][0]["items"][0]["durationFrames"].clone();
        proof["saved_timeline_hash"] = json!(media_brain::hash(
            &root.join("craft/film/v1-preview.fcproj")
        )?);
        proof["dirty"] = session.execute(Inspect)?["dirty"].clone();
    }
    if matches!(step, Resized | Restored) {
        ensure!(state["ui"]["tool"] == "Razor", "Tool state was lost.");
    }
    if step == Restored {
        let n = session.execute(Autosave)?["status"]["journalsWritten"]
            .as_u64()
            .context("No journal service.")?;
        session.execute(Sequence {
            name: "Recovery proof",
            width: 1280,
            height: 720,
            fps: 24.,
        })?;
        until(|| {
            Ok(session.execute(Autosave)?["status"]["journalsWritten"]
                .as_u64()
                .unwrap_or_default()
                > n)
        })?;
        proof["sequence"] = session.execute(Inspect)?["activeSequence"].clone();
        proof["journal"] = session.execute(Autosave)?["status"]["journaledRevision"].clone();
        ensure!(
            session
                .execute(Timeline)?
                .to_string()
                .contains("Recovery proof"),
            "Missing unsaved change."
        );
        relay_sees_unsaved_timeline(root, endpoint)?;
        proof["live_mcp"] = json!(true);
    }
    if step == Recovered {
        let project = session.execute(Inspect)?;
        ensure!(
            !session.can_suspend(&state),
            "The recovered document could be closed by the idle timer."
        );
        proof["idle_protected"] = json!(true);
        let journal = session.execute(Autosave)?;
        ensure!(
            project["dirty"] == true && project["root"].to_string().contains("Recovery proof"),
            "Missing journal data. Project dirty {} and {} recovery candidates.",
            project["dirty"],
            journal["recoverable"]
        );
        proof["sequence"] = project["activeSequence"].clone();
        let doc = session.execute(Timeline)?;
        ensure!(
            doc.to_string().contains("Recovery proof"),
            "The editor did not recover the unsaved sequence."
        );
        proof["recovered"] = json!(true);
    }
    let file = format!("editor-{step:?}.png");
    session.execute(Screenshot(&output.join(&file)))?;
    proof["capture"] = json!(file);
    Ok(())
}

/// Go through the same executable and scoped stdio specification an ACP
/// client receives, then compare with changes that only exist in memory.
fn relay_sees_unsaved_timeline(root: &Path, endpoint: &Endpoint) -> Result<()> {
    use std::process::Stdio;
    let servers = mcp_hub::TaskServers::new(
        root,
        &mcp_hub::sibling("cutroom-mcp")?,
        std::slice::from_ref(endpoint),
    )?;
    let video = servers
        .specs
        .iter()
        .find(|s| s.name == "video")
        .context("Missing editor server.")?;
    ensure!(
        video.args[0] == "--relay" && video.env.is_empty(),
        "Expected private relay."
    );
    let mut child = video
        .launch_command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    acp_client::write_message(
        &mut input,
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{}}}),
    )?;
    acp_client::write_message(
        &mut input,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )?;
    acp_client::write_message(
        &mut input,
        &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"video.timeline","arguments":{}}}),
    )?;
    drop(input);
    let result = child.wait_with_output()?;
    ensure!(result.status.success(), "The agent's video server stopped.");
    let mut out = std::io::Cursor::new(result.stdout);
    ensure!(
        acp_client::read_message(&mut out)?["result"]["serverInfo"]["name"] == "video",
        "Wrong provider."
    );
    let response = acp_client::read_message(&mut out)?;
    ensure!(
        response["result"]["isError"] == false
            && response["result"]["content"][0]["text"]
                .as_str()
                .is_some_and(|s| s.contains("Recovery proof")),
        "The live MCP server missed the unsaved edit."
    );
    Ok(())
}
