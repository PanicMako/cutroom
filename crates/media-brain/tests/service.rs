use anyhow::{Result, ensure};
use interprocess::local_socket::{Stream, prelude::*};
use media_brain::service::socket_name;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
struct Stop(Child);
impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn rpc(
    input: &mut impl Write,
    output: &mut impl BufRead,
    method: &str,
    params: Value,
) -> Result<Value> {
    let req = json!({"jsonrpc":"2.0","method":method,"id":1,"params":params});
    writeln!(input, "{req}")?;
    input.flush()?;
    let mut line = String::new();
    output.read_line(&mut line)?;
    let reply: Value = serde_json::from_str(&line)?;
    assert_eq!(reply["id"], 1);
    ensure!(reply.get("error").is_none(), "RPC failed");
    Ok(reply["result"].clone())
}
#[test]
fn daemon_and_stdio_query_same_index() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path();
    let input = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/launch-demo");
    let socket = if cfg!(target_os = "macos") {
        path.join("rpc").display().to_string()
    } else {
        format!("media-brain-{}", std::process::id())
    };
    let mut daemon = Stop(
        Command::new(env!("CARGO_BIN_EXE_cutroom-brain"))
            .arg("--project")
            .arg(path)
            .arg("--in")
            .arg(input)
            .arg("--socket")
            .arg(&socket)
            .stdout(Stdio::null())
            .spawn()?,
    );
    let start = Instant::now();
    let stream = loop {
        if let Ok(connection) = Stream::connect(socket_name(&socket)?) {
            break connection;
        }
        ensure!(
            daemon.0.try_wait()?.is_none() && start.elapsed() < Duration::from_secs(45),
            "The daemon did not start."
        );
        std::thread::sleep(Duration::from_millis(30));
    };
    let mut client = Stop(
        Command::new(env!("CARGO_BIN_EXE_cutroom-index"))
            .arg("--project")
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut stdin = client.0.stdin.take().unwrap();
    let mut stdout = BufReader::new(client.0.stdout.take().unwrap());
    let mut call = |method: &str, params| rpc(&mut stdin, &mut stdout, method, params);
    let init = call("initialize", json!({"protocolVersion":"2025-06-18"}))?;
    assert_eq!(init["serverInfo"]["name"], "cutroom-index");
    let catalog = call("tools/list", json!({}))?;
    assert_eq!(catalog["tools"].as_array().unwrap().len(), 8);
    let mut tool = |name: &str, args: Value| -> Result<Value> {
        let result = call("tools/call", json!({"name":name,"arguments":args}))?;
        ensure!(result["isError"] == false, "Tool {name} failed");
        Ok(serde_json::from_str(
            result["content"][0]["text"].as_str().unwrap(),
        )?)
    };
    let digest = tool("summary", json!({}))?;
    let local = rpc(
        &mut &stream,
        &mut BufReader::new(&stream),
        "tools/call",
        json!({"name":"summary","arguments":{}}),
    )?;
    assert_eq!(
        digest,
        serde_json::from_str::<Value>(local["content"][0]["text"].as_str().unwrap())?
    );
    assert_eq!(digest["missing"], json!([4]));
    let media = digest["media"].as_array().unwrap();
    let id = |file: &str| &media.iter().find(|v| v["name"] == file).unwrap()["id"];
    let clip = json!({"media_id":id("intro.mp4")});
    assert!(
        !tool("search", json!({"query":"morning"}))?
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        tool(
            "get_transcript",
            json!({"media_id":id("intro.mp4"),"range":[0.0,2.0]})
        )?
        .as_array()
        .unwrap()
        .len(),
        5
    );
    assert_eq!(
        tool("list_shots", clip.clone())?.as_array().unwrap().len(),
        1
    );
    assert_eq!(tool("get_flags", json!({}))?.as_array().unwrap().len(), 11);
    assert_eq!(
        tool("get_beats", json!({"media_id":id("pulse.wav")}))?
            .as_array()
            .unwrap()
            .len(),
        48
    );
    assert_eq!(tool("get_keyframes", clip)?.as_array().unwrap().len(), 2);
    assert_eq!(
        tool("script_coverage", json!({}))?
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        call(
            "tools/call",
            json!({"name":"summary","arguments":{"path":"outside"}})
        )?["isError"],
        true
    );
    drop(stdin);
    assert!(client.0.wait()?.success());
    Ok(())
}
