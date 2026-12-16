//! One transfer belongs to one request. The worker owns all disk and network IO.
use egui::Ui;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use ui_kit::{Palette, ghost, label};

#[derive(Default)]
pub(super) struct Transfer {
    received: AtomicU64,
    total: AtomicU64,
    cancel: AtomicBool,
}

pub(super) fn size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else {
        format!("{} KB", bytes.div_ceil(1000))
    }
}

impl Transfer {
    pub fn progress(&self, bytes: u64, total: u64) -> bool {
        self.received.store(bytes, Ordering::Relaxed);
        self.total.store(total, Ordering::Release);
        !self.cancel.load(Ordering::Acquire)
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub fn paint(&self, ui: &mut Ui, t: Palette) {
        let total = self.total.load(Ordering::Acquire);
        let bytes = self.received.load(Ordering::Relaxed);
        let fraction = bytes as f32 / total.max(1) as f32;
        ui.horizontal(|ui| {
            let text = if total == 0 {
                "Checking the signed release…".to_owned()
            } else if bytes >= total {
                "Verifying files…".to_owned()
            } else {
                format!(
                    "{} of {}  ·  {:.0}%",
                    size(bytes),
                    size(total),
                    fraction * 100.
                )
            };
            ui.label(label(text, 12., t.muted));
            if self.cancel.load(Ordering::Acquire) {
                ui.label(label("Stopping…", 12., t.dim));
            } else if (total == 0 || bytes < total) && ghost(ui, t, "Stop download") {
                self.cancel();
            }
        });
        ui.add(
            egui::ProgressBar::new(fraction)
                .desired_height(5.)
                .fill(t.accent),
        );
        ui.ctx().request_repaint_after(Duration::from_millis(60));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stopping_one_operation_does_not_affect_a_retry() {
        let first = Transfer::default();
        assert!(first.progress(0, 100));
        assert!(first.progress(20, 100));
        first.cancel();
        assert!(!first.progress(50, 100));
        assert!(!first.progress(100, 100));
        assert!(Transfer::default().progress(0, 100));
        assert_eq!(size(95_700_000), "95.7 MB");
        assert_eq!(size(1_750_000_000), "1.75 GB");
    }
}
