//! Editors accept a port number, not a socket. Keep the kernel reservation
//! through preparation and the process-local lease until the child is reaped.
use std::{
    collections::BTreeSet,
    io::{self, ErrorKind},
    net::{Ipv4Addr, TcpListener},
    sync::Mutex,
};

static CONTROL: Mutex<BTreeSet<u16>> = Mutex::new(BTreeSet::new());

pub(super) struct ControlPort {
    pub port: u16,
    listener: Option<TcpListener>,
}

impl ControlPort {
    pub fn reserve() -> io::Result<Self> {
        // Stay below the default ephemeral range on all three platforms.
        // In particular, a new outgoing connection must not take the number
        // between spawn and the editor's own bind.
        for _ in 0..64 {
            let random = getrandom::u32().map_err(|_| io::Error::other("No system entropy."))?;
            let port = 16384 + (random % 16384) as u16;
            match Self::reserve_at(port) {
                Err(e)
                    if matches!(e.kind(), ErrorKind::AddrInUse | ErrorKind::PermissionDenied) => {}
                result => return result,
            }
        }
        Err(ErrorKind::AddrInUse.into())
    }

    fn reserve_at(port: u16) -> io::Result<Self> {
        let mut leased = CONTROL.lock().unwrap();
        if leased.contains(&port) {
            return Err(ErrorKind::AddrInUse.into());
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        leased.insert(port);
        Ok(Self {
            port,
            listener: Some(listener),
        })
    }

    pub fn hand_off(&mut self) {
        self.listener.take();
    }
}

impl Drop for ControlPort {
    fn drop(&mut self) {
        CONTROL.lock().unwrap().remove(&self.port);
    }
}

/// A machine may have a customized ephemeral range. Never use a number
/// assigned to a starting editor for its frame or file-picker connection.
pub(super) fn auxiliary() -> io::Result<TcpListener> {
    let leased = CONTROL.lock().unwrap();
    for _ in 0..64 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        if !leased.contains(&listener.local_addr()?.port()) {
            return Ok(listener);
        }
    }
    Err(ErrorKind::AddrInUse.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_editor_bind_keeps_its_number_until_exit() -> io::Result<()> {
        let mut reservation = ControlPort::reserve()?;
        let port = reservation.port;
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err());
        reservation.hand_off();
        assert!(
            matches!(ControlPort::reserve_at(port), Err(e) if e.kind() == ErrorKind::AddrInUse)
        );
        let editor = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        drop(editor);
        assert!(ControlPort::reserve_at(port).is_err());
        drop(reservation);
        assert_eq!(ControlPort::reserve_at(port)?.port, port);
        Ok(())
    }

    #[test]
    fn concurrent_warm_launches_isolate_control_frames_and_sheets() -> io::Result<()> {
        let jobs: Vec<_> = (0..craft_adapter::APPS.len())
            .map(|_| {
                std::thread::spawn(|| -> io::Result<_> {
                    let mut lease = ControlPort::reserve()?;
                    lease.hand_off();
                    Ok((lease, auxiliary()?, auxiliary()?))
                })
            })
            .collect();
        let active = jobs
            .into_iter()
            .map(|job| job.join().unwrap())
            .collect::<io::Result<Vec<_>>>()?;
        let mut ports = BTreeSet::new();
        for (lease, frame, sheet) in &active {
            assert!(ports.insert(lease.port));
            for socket in [frame, sheet] {
                assert!(socket.local_addr()?.ip().is_loopback());
                assert!(ports.insert(socket.local_addr()?.port()));
            }
        }
        Ok(())
    }
}
