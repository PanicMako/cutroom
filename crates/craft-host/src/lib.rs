//! Desktop module lifecycle.
use std::time::Duration;
pub const PING_PERIOD: Duration = Duration::from_secs(2);
pub const IDLE_LIMIT: Duration = Duration::from_secs(15 * 60);
/// A value of zero keeps all tabs warm until the project closes.
pub fn idle_limit() -> Duration {
    idle_override().unwrap_or(IDLE_LIMIT)
}
pub fn idle_override() -> Option<Duration> {
    std::env::var("CUTROOM_IDLE_MINUTES")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .map(|n| {
            if n == 0 {
                Duration::MAX
            } else {
                Duration::from_secs(u64::from(n) * 60)
            }
        })
}
#[derive(Default, Debug)]
pub struct Health {
    missed: u8,
}
impl Health {
    pub fn ping(&mut self, responsive: bool) {
        self.missed = if responsive {
            0
        } else {
            self.missed.saturating_add(1)
        };
    }
    pub fn needs_restart(&self) -> bool {
        self.missed >= 3
    }
}
#[test]
fn health_requires_consecutive_misses() {
    let mut h = Health::default();
    for ok in [false, false, true, false, false] {
        h.ping(ok);
        assert!(!h.needs_restart())
    }
    h.ping(false);
    assert!(h.needs_restart());
    h.ping(true);
    assert!(!h.needs_restart());
}

mod dialog;
mod dock;
mod ports;
pub use cutroom_pane::dialog::{Kind as SheetKind, Request as SheetRequest};
pub use dialog::Sheet;
mod supervisor;
pub use cutroom_pane::{BACKEND, BACKENDS, Clipboard, Gpu, Input, Output, Texture, readback};
pub use dock::{Pane, Window};
pub use supervisor::{Editor, Launch, Phase, Snapshot};
