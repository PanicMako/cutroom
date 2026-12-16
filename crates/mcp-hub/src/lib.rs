//! Session-scoped tool servers.
pub const CORE_SERVERS: [&str; 3] = ["cutroom-index", "cutroom-project", "cutroom-render"];
pub fn server_for(tool: &str) -> Option<&'static str> {
    let (prefix, verb) = tool.split_once('.')?;
    if verb.is_empty() {
        return None;
    }
    CORE_SERVERS
        .into_iter()
        .find(|name| name.strip_prefix("cutroom-") == Some(prefix))
}
#[test]
fn rejects_ambiguous_tool_names() {
    assert_eq!(server_for("index.search"), Some(CORE_SERVERS[0]));
    for name in ["index.", ".read", "other.write", "render"] {
        assert_eq!(server_for(name), None)
    }
}

mod access;
mod chat;
mod editor;
pub(crate) use access::ToolIssue;
pub use chat::{Chat, LinkedEditor, check_chat_tools, run_chat};
#[cfg(feature = "translations")]
mod captions;
pub use access::{Activity, Approval};
mod author;
mod hub;
#[cfg(feature = "translations")]
pub use captions::{Translation, translate};
mod process;
mod relay;
mod revision;
mod tools;
pub use hub::Hub;
pub use process::{
    Action, SessionRequest, run_scoped, run_task, run_with_editors, servers, sibling,
};
pub use relay::{TaskServers, forward};
pub use tools::{capabilities, craft_name};

#[cfg(test)]
mod edit_tests;
