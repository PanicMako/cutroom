//! On each OS installers keep executables together and put immutable resources
//! next to that directory. Never resolve helpers against a project or the CWD.
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
};

#[derive(Debug)]
struct Layout {
    bin: PathBuf,
    resources: PathBuf,
}

impl Layout {
    fn from_executable(path: &Path) -> Option<Self> {
        let bin = path.parent()?.to_owned();
        let resources = bin.parent()?.join("Resources");
        resources
            .join("branding.toml")
            .is_file()
            .then_some(Self { bin, resources })
    }
}

static PACKAGE: LazyLock<Option<Layout>> =
    LazyLock::new(|| Layout::from_executable(&env::current_exe().ok()?));

pub fn resources() -> Option<&'static Path> {
    PACKAGE.as_ref().map(|layout| layout.resources.as_path())
}

pub fn demo() -> PathBuf {
    resources()
        .map(|dir| dir.join("launch-demo"))
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/launch-demo"))
}

/// A headless job communicates through pipes. Windows otherwise allocates
/// an extra console when a GUI process starts a console executable.
pub fn worker_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
}

fn utility(layout: Option<&Layout>, name: &str) -> Command {
    match layout {
        Some(l) => worker_command(l.bin.join(format!("{name}{}", env::consts::EXE_SUFFIX))),
        None => worker_command(name),
    }
}
pub fn ffmpeg() -> Command {
    utility(PACKAGE.as_ref(), "ffmpeg")
}
pub fn ffprobe() -> Command {
    utility(PACKAGE.as_ref(), "ffprobe")
}

#[test]
fn package_uses_private_tools_and_demo_even_with_spaces_in_the_path() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Studio with spaces");
    let exe = root.join("MacOS/Studio");
    assert!(Layout::from_executable(&exe).is_none());
    std::fs::create_dir_all(root.join("Resources"))?;
    std::fs::write(root.join("Resources/branding.toml"), "")?;
    let layout = Layout::from_executable(&exe).unwrap();
    assert_eq!(layout.resources, root.join("Resources"));
    for tool in ["ffmpeg", "ffprobe"] {
        assert_eq!(
            Path::new(utility(Some(&layout), tool).get_program()),
            root.join("MacOS")
                .join(format!("{tool}{}", env::consts::EXE_SUFFIX))
        );
        assert_eq!(
            Path::new(utility(None, tool).get_program()),
            Path::new(tool)
        );
    }
    Ok(())
}
