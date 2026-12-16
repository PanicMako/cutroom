//! Read-only CI check for the deployed channel. Uses the same signature,
//! schema and size checks as the desktop. Fetches no archives.
use anyhow::{Context, Result};
use std::{env, path::PathBuf};

fn main() -> Result<()> {
    let directory = PathBuf::from(env::args_os().nth(1).context("Expected a channel folder")?);
    let key = env::var("CUTROOM_INDEX_PUBLIC_KEY").context("Configure the trusted publisher")?;
    let catalog = module_manager::Repository::verified_channel(&directory, &key)?;
    println!(
        "Verified the signed channel at revision {}.",
        catalog.revision
    );
    Ok(())
}
