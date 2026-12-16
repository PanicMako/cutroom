//! Client capabilities and agent discovery.
pub const ACP_VERSION: u32 = 1;
pub const KNOWN_AGENTS: [(&str, &str); 5] = [
    ("codex", "codex-acp"),
    ("claude", "claude-agent-acp"),
    ("gemini", "gemini"),
    ("opencode", "opencode"),
    ("qwen", "qwen"),
];
pub fn launch_args(executable: &str) -> Option<&'static [&'static str]> {
    match executable {
        "codex-acp" | "claude-agent-acp" | "claude-code-acp" | "claude-acp" => Some(&[]),
        "gemini" | "qwen" => Some(&["--acp"]),
        "opencode" => Some(&["acp"]),
        _ => None,
    }
}
#[test]
fn discovery_distinguishes_an_agent_from_its_adapter() {
    assert!(launch_args("codex").is_none());
    for (_, adapter) in KNOWN_AGENTS {
        assert!(launch_args(adapter).is_some())
    }
}

mod registry;
pub use registry::*;
mod search;
mod session;
pub use session::*;
