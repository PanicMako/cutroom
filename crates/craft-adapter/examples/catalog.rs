//! Inspect an exact command or upstream option while updating a map.
use craft_adapter::APPS;
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let Some(name) = args.next() else {
        anyhow::bail!("Choose a pinned upstream name and its CLI options.")
    };
    let app = APPS
        .into_iter()
        .find(|a| name == a.slug())
        .ok_or_else(|| anyhow::anyhow!("Unknown module"))?;
    let status = std::process::Command::new(app.cli()).args(args).status()?;
    std::process::exit(status.code().unwrap_or(1));
}
