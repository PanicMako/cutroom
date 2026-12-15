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
