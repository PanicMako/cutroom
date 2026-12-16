use super::Sample;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConnectionExt, MapState},
};

pub(super) fn sample(shell: u32, editors: &[u32]) -> Result<Sample> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return wayland(shell, editors);
    }
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| -> Result<u32> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
    let property = |id, key, kind: AtomEnum| -> Result<Vec<u32>> {
        let reply = conn.get_property(false, id, key, kind, 0, 65536)?.reply()?;
        Ok(reply.value32().map(Iterator::collect).unwrap_or_default())
    };
    let clients = property(root, atom(b"_NET_CLIENT_LIST")?, AtomEnum::WINDOW)?;
    ensure!(
        !clients.is_empty(),
        "Start an EWMH window manager such as Openbox for the X11 check."
    );
    let pid_key = atom(b"_NET_WM_PID")?;
    let state = atom(b"_NET_WM_STATE")?;
    let excluded = atom(b"_NET_WM_STATE_SKIP_TASKBAR")?;
    let mut sample = Sample::new("X11 / EWMH");
    for id in clients {
        let Ok(pids) = property(id, pid_key, AtomEnum::CARDINAL) else {
            continue;
        };
        let Some(&pid) = pids.first() else { continue };
        if pid != shell && !editors.contains(&pid) {
            continue;
        }
        if conn.get_window_attributes(id)?.reply()?.map_state == MapState::VIEWABLE {
            sample.visible.push((pid, id.into()));
        }
        if editors.contains(&pid) && !property(id, state, AtomEnum::ATOM)?.contains(&excluded) {
            sample.taskbar.push(pid);
        }
    }
    Ok(sample)
}

// Wayland has no global client enumeration API. Ask the actual compositor
// for its tree and fail on other compositors instead of claiming a count.
fn wayland(shell: u32, editors: &[u32]) -> Result<Sample> {
    let sway = std::env::var_os("SWAYSOCK").is_some();
    let mut cmd = if sway {
        let mut cmd = std::process::Command::new("swaymsg");
        cmd.args(["-r", "-t", "get_tree"]);
        cmd
    } else {
        let mut cmd = std::process::Command::new("hyprctl");
        cmd.args(["clients", "-j"]);
        cmd
    };
    let result = cmd
        .output()
        .context("Run this check under Sway or Hyprland to enumerate native Wayland toplevels.")?;
    ensure!(
        result.status.success(),
        "Could not read the Wayland compositor's client tree."
    );
    let tree: Value = serde_json::from_slice(&result.stdout)?;
    let mut sample = Sample::new(if sway {
        "Wayland / Sway"
    } else {
        "Wayland / Hyprland"
    });
    let mut nodes = if sway {
        vec![&tree]
    } else {
        tree.as_array()
            .context("Missing Hyprland clients.")?
            .iter()
            .collect()
    };
    while let Some(node) = nodes.pop() {
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node[key].as_array() {
                nodes.extend(children);
            }
        }
        let Some(pid) = node["pid"].as_u64().map(|pid| pid as u32) else {
            continue;
        };
        if pid != shell && !editors.contains(&pid) {
            continue;
        }
        if editors.contains(&pid) {
            sample.taskbar.push(pid);
        }
        if node["visible"] == true || (node["mapped"] == true && node["hidden"] != true) {
            let id = node["id"]
                .as_u64()
                .or_else(|| {
                    u64::from_str_radix(node["address"].as_str()?.trim_start_matches("0x"), 16).ok()
                })
                .context("Unknown Wayland window ID.")?;
            sample.visible.push((pid, id));
        }
    }
    Ok(sample)
}
