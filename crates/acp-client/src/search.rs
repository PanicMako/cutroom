//! Finder and desktop launchers normally omit the user's shell PATH. Resolve
//! installed runtimes without executing shell startup scripts or changing the
//! environment of the shell, media workers or native editors.
use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn desktop_paths(dirs: &mut Vec<PathBuf>, home: &Path) {
    let mut add = |path: PathBuf| {
        if path.is_absolute() && path.is_dir() && !dirs.contains(&path) {
            dirs.push(path);
        }
    };
    for suffix in [
        ".local/bin",
        ".bun/bin",
        ".opencode/bin",
        ".volta/bin",
        ".npm-global/bin",
        ".cargo/bin",
    ] {
        add(home.join(suffix));
    }
    if let Ok(nodes) = fs::read_dir(home.join(".nvm/versions/node")) {
        let mut versions = nodes
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let version = semver::Version::parse(name.to_str()?.strip_prefix('v')?).ok()?;
                Some((version, entry.path().join("bin")))
            })
            .collect::<Vec<_>>();
        versions.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, path) in versions {
            add(path);
        }
    }
    if cfg!(target_os = "macos") {
        add("/opt/homebrew/bin".into());
    }
    add("/usr/local/bin".into());
}

pub(crate) fn dirs() -> Vec<PathBuf> {
    let mut paths = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|path| path.is_absolute())
        .collect();
    if cfg!(unix)
        && project::resources().is_some()
        && let Some(home) = directories::BaseDirs::new()
    {
        desktop_paths(&mut paths, home.home_dir());
    }
    paths
}

pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = project::worker_command(program);
    // Many adapters use "#!/usr/bin/env node" or spawn their own CLI.
    if cfg!(unix)
        && project::resources().is_some()
        && let Ok(path) = env::join_paths(dirs())
    {
        cmd.env("PATH", path);
    }
    cmd
}

#[test]
fn desktop_search_respects_precedence_and_numeric_node_versions() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    let prefix = home.join(".bun/bin");
    let nodes = home.join(".nvm/versions/node");
    let newest = nodes.join("v24.12.4/bin");
    let older = nodes.join("v9.1.2/bin");
    let invalid = nodes.join("current/bin");
    for path in [&prefix, &newest, &older, &invalid] {
        fs::create_dir_all(path)?;
    }
    let mut paths = vec![prefix.clone()];
    desktop_paths(&mut paths, home);
    assert_eq!(&paths[..3], &[prefix.clone(), newest.clone(), older]);
    assert!(!paths.contains(&invalid));
    assert!(paths.iter().all(|path| path.is_absolute()));
    let cli = format!("codex{}", env::consts::EXE_SUFFIX);
    fs::copy(env::current_exe()?, newest.join(&cli))?;
    fs::copy(env::current_exe()?, prefix.join(&cli))?;
    let detected = crate::discover_at(&paths, home, &[]);
    assert_eq!(
        detected.iter().find(|d| d.id == "codex").unwrap().cli,
        Some(prefix.join(cli))
    );
    Ok(())
}
