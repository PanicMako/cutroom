//! Project-scoped read tools. Neither stdio nor socket clients supply filesystem paths.
use crate::{Index, Media};
use anyhow::{Context, Result, bail, ensure};
use interprocess::local_socket::{
    GenericFilePath, GenericNamespaced, ListenerOptions, Name, prelude::*,
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
};

pub fn tools() -> Vec<Value> {
    let media = json!({"type":"string","description":"Media ID from summary"});
    [
        ("search","Find transcript words or related clips",json!({"query":{"type":"string"},"kinds":{"type":"array","items":{"type":"string"}}}),vec!["query"]),
        ("get_transcript","Read timed words in an optional range of seconds",json!({"media_id":media,"range":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2}}),vec!["media_id"]),
        ("list_shots","List shot intervals in seconds",json!({"media_id":media}),vec!["media_id"]),
        ("get_flags","Read quality flags and affected times",json!({"media_id":media}),vec![]),
        ("get_beats","Read beat times in seconds",json!({"media_id":media}),vec!["media_id"]),
        ("get_keyframes","List local JPEG locations with optional minimum interval in seconds",json!({"media_id":media,"every":{"type":"number","minimum":0}}),vec!["media_id"]),
        ("script_coverage","Find takes and gaps for each script line",json!({}),vec![]),
        ("summary","Read a compact digest of bins, takes and missing shots",json!({}),vec![]),
    ].into_iter().map(|(name,description,properties,required)|json!({
        "name":name,"description":description,
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false},
        "annotations":{"readOnlyHint":true,"openWorldHint":false,"destructiveHint":false}
    })).collect()
}
pub fn query(db: &Index, name: &str, args: &Value) -> Result<Value> {
    let schema = tools()
        .into_iter()
        .find(|s| s["name"] == name)
        .context("Unknown index tool")?;
    let input = &schema["inputSchema"];
    let map = args.as_object().context("Expected tool arguments")?;
    ensure!(
        map.keys().all(|key| input["properties"].get(key).is_some()),
        "Unknown index argument"
    );
    for k in input["required"].as_array().unwrap() {
        ensure!(
            map.contains_key(k.as_str().unwrap()),
            "Missing index argument"
        )
    }
    if name == "search" {
        let query = args["query"].as_str().context("Enter a search phrase.")?;
        let kinds = args
            .get("kinds")
            .cloned()
            .map(serde_json::from_value::<Vec<crate::Bin>>)
            .transpose()?
            .unwrap_or_default();
        return Ok(json!(db.search(query, &kinds)?));
    }
    let library = db.load()?;
    let id = args
        .get("media_id")
        .map(|v| v.as_str().context("Choose a clip."))
        .transpose()?;
    let media = || -> Result<&Media> {
        library
            .by_id(id.context("Choose a clip.")?)
            .context("No matching clip")
    };
    Ok(match name{
        "summary"=>json!({"media":library.media.iter().map(|m|json!({"id":m.id,"name":m.name(),"bin":m.bin,"duration":m.probe.duration,"shots":m.visual.cuts.len()+1,"flags":m.flags,"words":m.words.len()})).collect::<Vec<_>>(),"missing":library.missing().map(|l|l.number).collect::<Vec<_>>()}),
        "get_transcript"=>{
            let range=args.get("range").cloned().map(serde_json::from_value::<[f64;2]>).transpose()?.unwrap_or([0.,f64::MAX]);
            ensure!(range[0]>=0.&&range[0]<range[1],"Choose a valid time range.");
            json!(media()?.words.iter().filter(|w|w.end>range[0] && w.start<range[1]).collect::<Vec<_>>())
        }
        "get_flags"=>json!(library.media.iter().filter(|m|id.is_none_or(|i|i==m.id)).map(|m|json!({"media_id":m.id,"flags":m.flags,"clipping":m.audio.clipping,"silence":m.audio.silence})).collect::<Vec<_>>()),
        "list_shots"=>json!(media()?.shots()),
        "get_beats"=>json!(media()?.audio.beats),
        "get_keyframes"=>{
            let every=args.get("every").map(|v|v.as_f64().context("Choose the minimum interval.")).transpose()?.unwrap_or(0.);
            ensure!(every>=0.,"Choose a nonnegative interval.");
            let mut last= -f64::MAX;
            json!(media()?.frames.iter().filter(|frame|if frame.at-last>=every{last=frame.at;true}else{false}).collect::<Vec<_>>())
        }
        "script_coverage"=>json!(library.lines),
        _=>bail!("Unknown index tool"),
    })
}
pub fn handle(db: &Index, request: &Value) -> Option<Value> {
    let id = request.get("id")?;
    let params = &request["params"];
    let result = match request["method"].as_str()? {
        "initialize" => {
            json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"cutroom-index","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":tools()}),
        "tools/call" => {
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match query(db, params["name"].as_str().unwrap_or_default(), &args) {
                Ok(v) => json!({"content":[{"type":"text","text":v.to_string()}],"isError":false}),
                Err(_) => {
                    json!({"content":[{"type":"text","text":"Could not query the index. Check the tool arguments and refresh the media."}],"isError":true})
                }
            }
        }
        _ => {
            return Some(
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unknown index method. Request tools/list."}}),
            );
        }
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
pub fn serve(db: &Index, mut reader: impl BufRead, mut writer: impl Write) -> Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader
            .by_ref()
            .take(4 * 1024 * 1024)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        ensure!(
            line.ends_with(b"\n"),
            "Request too large. Split the query and try again."
        );
        let reply = match serde_json::from_slice::<Value>(&line) {
            Ok(request) => handle(db, &request),
            Err(_) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Send one JSON request per line."}}),
            ),
        };
        if let Some(value) = reply {
            writeln!(writer, "{value}")?;
            writer.flush()?;
        }
    }
}
pub fn socket_name(name: &str) -> Result<Name<'_>> {
    if GenericNamespaced::is_supported() {
        Ok(name.to_ns_name::<GenericNamespaced>()?)
    } else {
        Ok(name.to_fs_name::<GenericFilePath>()?)
    }
}
pub fn listen(project: &Path, address: &str) -> Result<()> {
    let listener = ListenerOptions::new()
        .name(socket_name(address)?)
        .create_sync()?;
    for stream in listener.incoming() {
        let stream = stream?;
        let root = project.to_path_buf();
        std::thread::spawn(move || {
            if let Ok(db) = Index::open(&root) {
                let _ = serve(&db, BufReader::new(&stream), &stream);
            }
        });
    }
    Ok(())
}

/// Send one local tool request from a background client. Open a fresh stream
/// for each search to keep an abandoned query from blocking the next one.
pub fn remote(address: &str, name: &str, args: Value) -> Result<Value> {
    let mut stream = interprocess::local_socket::Stream::connect(socket_name(address)?)?;
    writeln!(
        stream,
        "{}",
        json!({"jsonrpc":"2.0","method":"tools/call","id":1,"params":{"name":name,"arguments":args}})
    )?;
    stream.flush()?;
    let mut line = String::new();
    BufReader::new(&stream)
        .take(16 * 1024 * 1024)
        .read_line(&mut line)?;
    let reply: Value = serde_json::from_str(&line)?;
    ensure!(
        reply["result"]["isError"] == false,
        "Refresh the local media index."
    );
    Ok(serde_json::from_str(
        reply["result"]["content"][0]["text"]
            .as_str()
            .context("No media response.")?,
    )?)
}
