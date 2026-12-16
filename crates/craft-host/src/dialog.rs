//! Separate from the frame socket because several editors expose a blocking
//! picker callback. A user can leave a sheet open without tripping the watchdog.
use anyhow::{Result, ensure};
use cutroom_pane::{dialog::Request, read, send};
use std::{
    io::{BufReader, Read},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

pub struct Sheet {
    pub request: Request,
    reply: mpsc::SyncSender<Vec<PathBuf>>,
}
impl Sheet {
    pub fn respond(self, paths: Vec<PathBuf>) {
        let _ = self.reply.send(paths);
    }
}

#[derive(Default)]
pub(super) struct Broker {
    pending: Mutex<Option<Sheet>>,
    waiting: AtomicBool,
    stopping: AtomicBool,
}
impl Broker {
    pub fn take(&self) -> Option<Sheet> {
        self.pending.lock().unwrap().take()
    }
    pub fn waiting(&self) -> bool {
        self.waiting.load(Ordering::Acquire)
    }
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.take();
    }

    pub fn serve(
        self: &Arc<Self>,
        cmd: &mut Command,
        nonce: String,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<()> {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        cmd.env("CUTROOM_FILES", socket.local_addr()?.port().to_string());
        socket.set_nonblocking(true)?;
        let broker = Arc::downgrade(self);
        thread::Builder::new()
            .name("pane-sheets".into())
            .spawn(move || {
                loop {
                    let Some(broker) = broker.upgrade() else {
                        break;
                    };
                    if broker.stopping.load(Ordering::Acquire) {
                        break;
                    }
                    match socket.accept() {
                        Ok((stream, addr)) if addr.ip().is_loopback() => {
                            let _ = broker.handle(stream, &nonce, &*wake);
                            broker.waiting.store(false, Ordering::Release);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            drop(broker);
                            thread::sleep(Duration::from_millis(40));
                        }
                        _ => break,
                    }
                }
            })?;
        Ok(())
    }

    fn handle(&self, mut stream: TcpStream, nonce: &str, wake: &dyn Fn()) -> Result<()> {
        // On Darwin accept inherits O_NONBLOCK. Read the entire sheet
        // request with a deadline even when it arrives in several packets.
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let (key, request): (String, Request) =
            read(&mut BufReader::new((&stream).take(128 * 1024)))?;
        ensure!(key == nonce, "Unrecognized sheet request.");
        let (reply, rx) = mpsc::sync_channel(1);
        self.waiting.store(true, Ordering::Release);
        *self.pending.lock().unwrap() = Some(Sheet { request, reply });
        wake();
        let paths = loop {
            if self.stopping.load(Ordering::Acquire) {
                break vec![];
            }
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(paths) => break paths,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break vec![],
            }
        };
        self.take();
        send(&mut stream, &paths)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_sheet_request_can_arrive_in_separate_packets() -> Result<()> {
        use std::io::Write;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let mut client = TcpStream::connect(listener.local_addr()?)?;
        client.set_read_timeout(Some(Duration::from_secs(3)))?;
        let (peer, _) = listener.accept()?;
        // Darwin inherits the listening socket's status on accept.
        peer.set_nonblocking(true)?;
        let mut bytes = vec![];
        send(&mut bytes, &("key", Request::default()))?;
        client.write_all(&bytes[..3])?;
        let worker = thread::spawn(move || {
            let broker = Broker::default();
            broker.handle(peer, "key", &|| {
                broker.take().unwrap().respond(vec!["clip.mov".into()]);
            })
        });
        thread::sleep(Duration::from_millis(50));
        client.write_all(&bytes[3..])?;
        worker.join().unwrap()?;
        assert_eq!(
            read::<Vec<PathBuf>>(&mut BufReader::new(client))?,
            [PathBuf::from("clip.mov")]
        );
        Ok(())
    }

    #[test]
    fn only_authenticated_sheets_get_a_reply_and_shutdown_cancels() -> Result<()> {
        let broker = Arc::new(Broker::default());
        let mut command = Command::new("test");
        broker.serve(&mut command, "secret".into(), Arc::new(|| {}))?;
        let port = command
            .get_envs()
            .find(|(key, _)| *key == "CUTROOM_FILES")
            .unwrap()
            .1
            .unwrap()
            .to_str()
            .unwrap()
            .parse::<u16>()?;
        let ask = |key: &str| -> Result<_> {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
            stream.set_read_timeout(Some(Duration::from_secs(3)))?;
            send(&mut stream, &(key, Request::default()))?;
            Ok(BufReader::new(stream))
        };
        let mut wrong = ask("untrusted")?;
        assert!(read::<Vec<PathBuf>>(&mut wrong).is_err());
        assert!(!broker.waiting());
        let mut request = ask("secret")?;
        let start = std::time::Instant::now();
        loop {
            if let Some(sheet) = broker.take() {
                sheet.respond(vec!["काम/cover.psd".into()]);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            read::<Vec<PathBuf>>(&mut request)?,
            vec![PathBuf::from("काम/cover.psd")]
        );
        let mut waiting = ask("secret")?;
        while broker.pending.lock().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(5));
        }
        broker.stop();
        assert!(read::<Vec<PathBuf>>(&mut waiting)?.is_empty());
        Ok(())
    }
}
