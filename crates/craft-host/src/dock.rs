//! The private pane protocol carries viewport, input and frame ownership.
//! Editor operations, including tests, stay on craft-adapter's public transports.
use anyhow::{Result, ensure};
use cutroom_pane::{Bounds, Inbox, Input, Reply, Turn, read, send};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    process::Command,
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pane {
    pub position: [i32; 2],
    pub size: [u32; 2],
    pub visible: bool,
    pub front: bool,
}
impl Pane {
    pub fn hidden(self) -> Self {
        Self {
            visible: false,
            front: false,
            ..self
        }
    }
    pub fn matches(&self, window: &Window) -> bool {
        window.visible == Some(self.visible)
            && !window.decorated
            && (!self.visible
                || (window.position.is_some_and(|pos| {
                    pos[0].abs_diff(self.position[0]) <= 2 && pos[1].abs_diff(self.position[1]) <= 2
                }) && self
                    .size
                    .iter()
                    .zip(window.size)
                    .all(|(a, b)| a.abs_diff(b) <= 2)))
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Window {
    pub serial: u64,
    /// A hosted Mac window must stay out of the Dock. Older module
    /// revisions do not report this field.
    #[serde(default)]
    pub accessory: Option<bool>,
    pub visible: Option<bool>,
    pub decorated: bool,
    pub position: Option<[i32; 2]>,
    pub size: [u32; 2],
    pub focus: bool,
    pub scale: f64,
    pub shortcut: u8,
}
pub struct Listener {
    socket: TcpListener,
    nonce: String,
}
impl Listener {
    pub fn prepare(cmd: &mut Command) -> Result<Self> {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_nonblocking(true)?;
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)
            .map_err(|_| anyhow::anyhow!("Unable to initialize a private connection."))?;
        let nonce = hex::encode(bytes);
        cmd.env("CUTROOM_EMBED", socket.local_addr()?.port().to_string())
            .env("CUTROOM_SURFACE", cutroom_pane::ABI)
            .env("CUTROOM_EMBED_NONCE", &nonce);
        Ok(Self { socket, nonce })
    }
    pub fn inbox(&self) -> Result<Inbox> {
        Inbox::new(&self.nonce)
    }
    pub(super) fn nonce(&self) -> String {
        self.nonce.clone()
    }
    pub fn accept(&self) -> Result<Option<Dock>> {
        let (stream, addr) = match self.socket.accept() {
            Ok(x) => x,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        ensure!(addr.ip().is_loopback(), "Expected a local window.");
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_millis(750)))?;
        stream.set_write_timeout(Some(Duration::from_millis(750)))?;
        stream.set_nodelay(true)?;
        let mut io = BufReader::new(stream);
        let mut handshake = String::new();
        if io.by_ref().take(66).read_line(&mut handshake).is_err()
            || handshake.trim_end() != self.nonce
        {
            return Ok(None);
        }
        // Winit may queue the first native operation behind font and graphics startup.
        io.get_mut()
            .set_read_timeout(Some(Duration::from_secs(25)))?;
        Ok(Some(Dock { io, serial: 0 }))
    }
}
pub struct Dock {
    io: BufReader<TcpStream>,
    serial: u64,
}
impl Dock {
    pub fn exchange(
        &mut self,
        pane: Pane,
        input: Input,
        sheets: &crate::dialog::Broker,
    ) -> Result<(Window, Reply)> {
        cutroom_pane::validate(pane.size)?;
        let [x, y] = pane.position;
        let [w, h] = pane.size;
        self.serial += 1;
        let bounds = Bounds(self.serial, pane.visible, x, y, w, h, pane.front);
        send(self.io.get_mut(), &Turn { bounds, input })?;
        // A synchronous picker pauses only the editor process. Wait without
        // counting a user-held sheet as a missed frame or health response.
        loop {
            match self.io.fill_buf() {
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) && sheets.waiting() =>
                {
                    continue;
                }
                other => {
                    other?;
                    break;
                }
            }
        }
        let reply: Reply = read(&mut self.io)?;
        ensure!(
            reply.serial == self.serial
                && (0.25..=8.).contains(&reply.scale)
                && reply.picture.is_none_or(|p| p.size == pane.size),
            "Invalid pane frame."
        );
        let window = Window {
            serial: reply.serial,
            accessory: reply.accessory,
            visible: reply.visible,
            decorated: reply.decorated,
            position: reply.position,
            size: reply.size,
            focus: reply.focus,
            scale: reply.scale,
            shortcut: reply.shortcut,
        };
        ensure!(
            pane.matches(&window),
            "The editor returned the wrong viewport."
        );
        Ok((window, reply))
    }
    pub fn place(&mut self, pane: Pane) -> Result<Window> {
        let Pane {
            position: [x, y],
            size: [w, h],
            visible,
            front,
        } = pane;
        ensure!(
            w > 0 && h > 0 && w <= 65535 && h <= 65535,
            "Invalid display dimensions."
        );
        self.serial += 1;
        let message = (self.serial, visible, x, y, w, h, front);
        writeln!(self.io.get_mut(), "{}", serde_json::to_string(&message)?)?;
        let mut reply = String::new();
        self.io.by_ref().take(1024).read_line(&mut reply)?;
        let window: Window = serde_json::from_str(&reply)?;
        if self.serial == 1 {
            self.io
                .get_mut()
                .set_read_timeout(Some(Duration::from_secs(25)))?;
        }
        ensure!(
            window.serial == self.serial && window.scale.is_finite() && window.scale > 0.,
            "Invalid docking acknowledgment."
        );
        Ok(window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_checks_real_window_bounds_and_visibility() {
        let pane = Pane {
            position: [-100, 56],
            size: [1920, 1080],
            visible: true,
            front: false,
        };
        let mut window = Window {
            serial: 3,
            accessory: None,
            visible: Some(true),
            decorated: false,
            position: Some([-100, 57]),
            size: pane.size,
            focus: false,
            scale: 2.,
            shortcut: 0,
        };
        assert!(pane.matches(&window));
        assert!(!pane.hidden().matches(&window));
        window.size[0] += 30;
        assert!(!pane.matches(&window));
        window.visible = Some(false);
        assert!(pane.hidden().matches(&window));
        window.decorated = true;
        assert!(!pane.hidden().matches(&window));
    }

    #[test]
    fn foreign_peer_and_stale_serial_cannot_place_the_window() -> Result<()> {
        let mut cmd = Command::new("probe");
        let listener = Listener::prepare(&mut cmd)?;
        let addr = listener.socket.local_addr()?;
        let mut wrong = TcpStream::connect(addr)?;
        writeln!(wrong, "no editor here")?;
        assert!(listener.accept()?.is_none());
        let key = listener.nonce.clone();
        let worker = std::thread::spawn(move || -> Result<()> {
            let mut peer = TcpStream::connect(addr)?;
            writeln!(peer, "{key}")?;
            let mut placement = String::new();
            BufReader::new(&peer).read_line(&mut placement)?;
            let tuple: serde_json::Value = serde_json::from_str(&placement)?;
            ensure!(
                tuple == serde_json::json!([1, true, -100, 40, 900, 700, false]),
                "Unexpected placement."
            );
            let stale = Window {
                serial: 0,
                accessory: None,
                position: Some([-100, 40]),
                size: [900, 700],
                visible: Some(true),
                decorated: false,
                scale: 2.,
                focus: false,
                shortcut: 0,
            };
            writeln!(peer, "{}", serde_json::to_string(&stale)?)?;
            Ok(())
        });
        let start = std::time::Instant::now();
        let mut dock = loop {
            if let Some(d) = listener.accept()? {
                break d;
            }
            ensure!(
                start.elapsed() < Duration::from_secs(2),
                "No test window connection."
            );
            std::thread::yield_now();
        };
        let pane = Pane {
            position: [-100, 40],
            size: [900, 700],
            visible: true,
            front: false,
        };
        assert!(
            dock.place(Pane {
                size: [0, 700],
                ..pane
            })
            .is_err()
        );
        assert!(dock.place(pane).is_err());
        worker.join().unwrap()?;
        Ok(())
    }
}
