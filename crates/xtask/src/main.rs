mod agent_install;
mod bundle;
mod chat;
mod distribution;
mod edits;
mod embed;
mod fixtures;
mod full;
mod installed;
mod module_e2e;
mod release;
mod single_window;
mod ui;
mod verify;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
#[derive(Parser)]
struct Args {
    #[command(subcommand)]
    task: Task,
}
#[derive(Subcommand)]
enum Task {
    MakeFixtures,
    ReleaseIndex(release::Options),
    #[command(hide = true)]
    CheckCandidate {
        module: String,
        assets: PathBuf,
        destination: PathBuf,
    },
    /// Build a target-specific editor release and its manifest.
    PackageModule {
        module: String,
        #[arg(long, default_value = "dist/editors")]
        out: PathBuf,
        #[arg(long, default_value = "third_party/bin")]
        bin: PathBuf,
    },
    /// Prepare immutable app resources for a native installer.
    StageShell {
        dest: PathBuf,
        #[arg(long)]
        offline_catalog: Option<PathBuf>,
    },
    VerifyOutputs {
        dir: PathBuf,
    },
    /// Independently compare every saved agent decision with the offline planner.
    VerifyAuthorship {
        dir: PathBuf,
    },
    /// Test a local offline installation using this build's trusted publisher.
    InstalledCheck {
        content: PathBuf,
        /// Verify Codex and Claude in the packaged CLI without sending a prompt.
        #[arg(long)]
        agents: bool,
        /// Run the native window audit in the packaged app on the completed edit.
        #[arg(long)]
        window: bool,
    },
    /// Exercise a timed chat revision in an isolated synthetic project.
    ChatCheck {
        /// Explicitly allow an authenticated external ACP provider.
        #[arg(long)]
        real: bool,
        /// Select a specific adapter for an authenticated check.
        #[arg(long, requires = "real")]
        agent: Option<String>,
    },
    /// Initialize the installed Codex and Claude adapters without sending a prompt.
    AcpCheck {
        /// Ensure both adapters request all nine sets of chat tools.
        #[arg(long)]
        tools: bool,
        /// Also use both Check connection controls in a native test window.
        #[arg(long)]
        native: bool,
        /// Inspect current Codex and Claude packages in the native registry picker.
        #[arg(long, requires = "native")]
        registry: bool,
    },
    /// Install both real ACP adapters in a temporary profile and check a packaged CLI.
    AcpRegistryCheck {
        cli: PathBuf,
    },
    /// Use the native picker to install and check both agents in a disposable profile.
    AcpInstallCheck,
    /// Test both installed adapters with synthetic responses on loopback.
    AcpTransportCheck {
        /// Install current registry adapters into a disposable directory.
        #[arg(long)]
        registry: bool,
        /// Exercise selection, chat and approval through the native shell.
        #[arg(long)]
        native: bool,
    },
    UiSmoke,
    /// Re-read screenshots and metadata from a completed UI run.
    CheckUiCaptures {
        dir: PathBuf,
    },
    WorkspaceCheck,
    EmbedCheck,
    /// Audit the OS window list, input path and recovery across all six workspaces.
    SingleWindowCheck,
    ModuleE2e,
    /// Test signed updates, cancellation, rollback and removal in a real window.
    StoreCheck,
    /// Sign all six installed modules for one self-contained offline build.
    OfflineSnapshot {
        out: PathBuf,
    },
    #[command(hide = true)]
    ModuleProbe {
        #[arg(long)]
        enabled: bool,
        #[arg(long)]
        defaults: Option<PathBuf>,
    },
    ModuleFeed {
        #[arg(long, default_value = "dist/modules")]
        out: PathBuf,
        /// Create the initial checkout-only catalog using a throwaway keypair.
        #[arg(long)]
        initialize: bool,
    },
    E2eFull,
    EditCheck,
    CiLocal,
}
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace location")
}
fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    std::env::set_current_dir(root())?;
    match args.task {
        Task::ReleaseIndex(opts) => release::run(opts),
        Task::CheckCandidate {
            module,
            assets,
            destination,
        } => distribution::check_candidate(&module, &assets, &destination),
        Task::PackageModule { module, out, bin } => {
            distribution::module(&module, &out, &bin).map(|_| ())
        }
        Task::StageShell {
            dest,
            offline_catalog,
        } => distribution::stage(&dest, offline_catalog),
        Task::ModuleFeed { out, initialize } => bundle::local_feed(out, initialize),
        Task::OfflineSnapshot { out } => bundle::offline_snapshot(&out),
        Task::ModuleE2e => module_e2e::check(),
        Task::StoreCheck => module_e2e::ui_check::check(),
        Task::ModuleProbe {
            enabled,
            defaults: Some(out),
        } if !enabled => module_e2e::defaults(&out),
        Task::ModuleProbe { enabled, .. } => module_e2e::probe(enabled),
        Task::MakeFixtures => fixtures::build(),
        Task::E2eFull => full::exercise(),
        Task::EditCheck => edits::check(),
        Task::ChatCheck { real, agent } => chat::check(real, agent.as_deref()),
        Task::AcpCheck {
            native,
            tools,
            registry,
        } => chat::connections(native, tools, registry),
        Task::AcpTransportCheck { registry, native } => chat::transport(registry, native),
        Task::AcpRegistryCheck { cli } => installed::registry_check(&cli),
        Task::AcpInstallCheck => agent_install::check(),
        Task::UiSmoke => ui::smoke(),
        Task::CheckUiCaptures { dir } => ui::check(&dir.canonicalize()?),
        Task::WorkspaceCheck => ui::workspace_check(),
        Task::EmbedCheck => embed::check(),
        Task::SingleWindowCheck => single_window::check(),
        Task::VerifyOutputs { dir } => verify::verify(&dir),
        Task::VerifyAuthorship { dir } => verify::authorship(&dir),
        Task::InstalledCheck {
            content,
            agents,
            window,
        } => installed::check(&content, agents, window),
        Task::CiLocal => {
            let python = std::env::var_os("CUTROOM_PYTHON").unwrap_or_else(|| "python3".into());
            let result = std::process::Command::new(python)
                .args(["scripts/ci.py", "--local"])
                .status()?;
            anyhow::ensure!(
                result.success(),
                "Native CI failed. See the failed step above."
            );
            Ok(())
        }
    }
}
#[test]
fn justfile_uses_known_tasks() {
    let file = std::fs::read_to_string(root().join("justfile")).unwrap();
    let mut count = 0;
    for line in file
        .lines()
        .filter_map(|line| line.split_once(" -p xtask -- ").map(|(_, argv)| argv))
    {
        Args::try_parse_from(std::iter::once("xtask").chain(line.split_whitespace())).unwrap();
        count += 1;
    }
    assert!(count >= 7);
}
