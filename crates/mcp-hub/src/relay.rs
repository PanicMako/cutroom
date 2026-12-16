//! Local stdio transport for open editor tabs. The ACP process only gets a
//! project-scoped MCP socket. The shell owns the editor control credentials.
use crate::{Hub, craft_name, servers};
use acp_client::{Server, read_message, write_message};
use anyhow::{Context, Result, ensure};
use craft_adapter::Endpoint;
use interprocess::local_socket::{
    GenericNamespaced, ListenerNonblockingMode, ListenerOptions, Stream, prelude::*,
};
use media_brain::service::socket_name;
use std::{
    io::{BufRead, BufReader, ErrorKind, Write},
    path::Path,
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

/// Keep these alive for the duration of one ACP task. A fresh stream per
/// JSON-RPC call lets cancellation close the listener even with an idle agent.
pub struct TaskServers {
    pub specs: Vec<Server>,
    relays: Vec<Relay>,
}
impl TaskServers {
    pub(crate) fn scoped(
        root: &Path,
        bin: &Path,
        live: &[Endpoint],
        queue: Option<render_farm::Queue>,
        access: crate::access::Access,
    ) -> Result<Self> {
        let mut group = Self {
            specs: servers(root, bin),
            relays: vec![],
        };
        // Never fall back to writing a closed copy of a linked document
        // while its editor is starting, recovering or otherwise unavailable.
        group.specs.retain(|s| {
            crate::tools::app(&s.name).is_none_or(|a| !access.unavailable.contains(&a))
        });
        for spec in &mut group.specs {
            let mut hub = Hub::new(root, &spec.name)?;
            hub.scope(access.clone());
            if let Some(ep) = live.iter().find(|ep| craft_name(ep.app) == spec.name) {
                hub.live(ep)?;
            }
            if spec.name == "cutroom-render"
                && let Some(worker) = &queue
            {
                hub.render_queue(worker.clone());
            }
            let relay = Relay::start(hub)?;
            spec.args = vec!["--relay".into(), relay.address.clone()];
            group.relays.push(relay);
        }
        Ok(group)
    }
    #[cfg(feature = "translations")]
    pub(crate) fn caption_task(
        root: &Path,
        bin: &Path,
        draft: crate::captions::Draft,
    ) -> Result<Self> {
        let mut group = Self::new(root, bin, &[])?;
        for spec in &mut group.specs {
            let mut hub = Hub::new(root, &spec.name)?;
            hub.captions_only(draft.clone());
            let relay = Relay::start(hub)?;
            spec.args = vec!["--relay".into(), relay.address.clone()];
            group.relays.push(relay);
        }
        Ok(group)
    }
    pub fn new(root: &Path, bin: &Path, live: &[Endpoint]) -> Result<Self> {
        let mut group = Self {
            specs: servers(root, bin),
            relays: Vec::new(),
        };
        for endpoint in live {
            let name = craft_name(endpoint.app);
            let Some(spec) = group.specs.iter_mut().find(|s| s.name == name) else {
                continue;
            };
            let mut hub = Hub::new(root, name)?;
            hub.live(endpoint)?;
            let relay = Relay::start(hub)?;
            spec.args = vec!["--relay".into(), relay.address.clone()];
            group.relays.push(relay);
        }
        Ok(group)
    }
    pub fn use_queue(&mut self, root: &Path, queue: render_farm::Queue) -> Result<()> {
        let spec = self
            .specs
            .iter_mut()
            .find(|s| s.name == "cutroom-render")
            .context("Choose a render service.")?;
        let mut hub = Hub::new(root, &spec.name)?;
        hub.render_queue(queue);
        let relay = Relay::start(hub)?;
        spec.args = vec!["--relay".into(), relay.address.clone()];
        self.relays.push(relay);
        Ok(())
    }
}

struct Relay {
    address: String,
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
    _dir: Option<tempfile::TempDir>,
}
impl Relay {
    fn start(mut hub: Hub) -> Result<Self> {
        let (address, dir) = if GenericNamespaced::is_supported() {
            (format!("cr-{}", uuid::Uuid::new_v4()), None)
        } else {
            let dir = tempfile::Builder::new().prefix("cr-").tempdir()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
            }
            (
                dir.path().join("m").to_string_lossy().into_owned(),
                Some(dir),
            )
        };
        let listener = ListenerOptions::new()
            .name(socket_name(&address)?)
            .create_sync()?;
        listener.set_nonblocking(ListenerNonblockingMode::Accept)?;
        let (stop, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            while matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                match listener.accept() {
                    Ok(stream) => {
                        let _ = reply(&mut hub, stream);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        if rx.recv_timeout(Duration::from_millis(10)).is_ok() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            address,
            stop,
            worker: Some(worker),
            _dir: dir,
        })
    }
}
impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn reply(hub: &mut Hub, mut stream: Stream) -> Result<()> {
    #[cfg(unix)]
    {
        // BSD sockets can inherit O_NONBLOCK from the listener. Only accept
        // should poll. A partial JSON line must wait for the rest of the
        // request, bounded by the socket timeouts below.
        stream.set_nonblocking(false)?;
        stream.set_recv_timeout(Some(Duration::from_secs(2)))?;
        stream.set_send_timeout(Some(Duration::from_secs(5)))?;
    }
    let request = read_message(&mut BufReader::new(&stream))?;
    if let Some(response) = hub.handle(&request) {
        write_message(&mut stream, &response)?;
    }
    Ok(())
}
pub fn forward(address: &str, mut reader: impl BufRead, mut writer: impl Write) -> Result<()> {
    while !reader.fill_buf()?.is_empty() {
        let request = read_message(&mut reader)?;
        let Some(id) = request.get("id") else {
            continue;
        };
        let mut stream = Stream::connect(socket_name(address)?)?;
        write_message(&mut stream, &request)?;
        let reply = read_message(&mut BufReader::new(&stream))?;
        ensure!(
            reply.get("id").context("Missing response ID.")? == id,
            "Unexpected editor response."
        );
        write_message(&mut writer, &reply)?;
    }
    Ok(())
}
