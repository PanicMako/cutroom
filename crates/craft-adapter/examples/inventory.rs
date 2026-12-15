//! Recheck the shipped --help pages and headless tools/list before changing the pins.
use anyhow::{Result, ensure};
use craft_adapter::APPS;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

fn main() -> Result<()> {
    let dest = PathBuf::from("out/inventory");
    fs::create_dir_all(&dest)?;
    for app in APPS {
        let cli = app.cli();
        let output = Command::new(&cli).arg("--help").output()?;
        fs::write(
            dest.join(format!("{}.txt", app.slug())),
            [output.stdout, output.stderr].concat(),
        )?;
        let mut child = Command::new(cli)
            .args(app.headless_args(&dest.canonicalize()?))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        for req in [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":env!("CARGO_PKG_NAME"),"version":env!("CARGO_PKG_VERSION")}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        ] {
            writeln!(input, "{req}")?;
            if let Some(id) = req.get("id") {
                loop {
                    let reply: Value = serde_json::from_str(
                        &lines
                            .next()
                            .ok_or_else(|| anyhow::anyhow!("No reply from {app:?}"))??,
                    )?;
                    if reply.get("id") != Some(id) {
                        continue;
                    }
                    ensure!(
                        reply.get("error").is_none(),
                        "{}: {}",
                        app.slug(),
                        reply["error"]
                    );
                    if id == 2 {
                        let tools = reply["result"]["tools"].as_array().unwrap();
                        println!(
                            "{} ({}): {}",
                            app.slug(),
                            tools.len(),
                            tools
                                .iter()
                                .map(|t| t["name"].as_str().unwrap())
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                        fs::write(
                            dest.join(format!("{}.json", app.slug())),
                            serde_json::to_vec_pretty(tools)?,
                        )?;
                        ensure!(
                            reply["result"]["nextCursor"].is_null(),
                            "Follow the tools cursor"
                        );
                    }
                    break;
                }
            }
        }
        drop(input);
        ensure!(child.wait()?.success(), "Server did not shut down cleanly");
    }
    Ok(())
}
