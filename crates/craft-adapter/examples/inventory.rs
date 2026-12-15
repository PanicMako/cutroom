//! Recheck the shipped --help pages and headless tools/list before changing the pins.
use anyhow::Result;
use craft_adapter::{APPS, Mcp};
use std::{fs, path::PathBuf, process::Command};
fn main() -> Result<()> {
    let dest = PathBuf::from("out/inventory");
    fs::create_dir_all(&dest)?;
    for app in APPS {
        let output = Command::new(app.cli()).arg("--help").output()?;
        fs::write(
            dest.join(format!("{}.txt", app.slug())),
            [output.stdout, output.stderr].concat(),
        )?;
        let tools = Mcp::headless(app, &dest)?.tools()?;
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
            serde_json::to_vec_pretty(&tools)?,
        )?;
    }
    Ok(())
}
