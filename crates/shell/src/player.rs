use crate::worker::{Bus, Message};
use egui::TextureHandle;
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};
pub struct Player {
    pub time: f64,
    pub playing: bool,
    pub second: usize,
    pub compare: bool,
    pub frames: [Option<TextureHandle>; 2],
    serial: [u64; 2],
    busy: [bool; 2],
    seen: [Option<(usize, u64)>; 2],
    last: Instant,
}
impl Default for Player {
    fn default() -> Self {
        Self {
            time: 0.6,
            playing: false,
            second: 1,
            compare: true,
            frames: [None, None],
            serial: [0, 0],
            busy: [false, false],
            seen: [None, None],
            last: Instant::now(),
        }
    }
}
impl Player {
    pub fn reset(&mut self) {
        let old = self.serial;
        *self = Self::default();
        self.serial = old.map(|v| v + 1);
    }
    pub fn receive(&mut self, slot: usize, serial: u64, frame: TextureHandle) {
        if serial == self.serial[slot] {
            self.frames[slot] = Some(frame);
            self.busy[slot] = false;
        }
    }
    pub fn update(&mut self, duration: f64) {
        let now = Instant::now();
        if self.playing {
            self.time = (self.time + (now - self.last).as_secs_f64().min(0.15)) % duration;
        }
        self.last = now;
    }
    pub fn request(&mut self, bus: &Bus, slot: usize, id: usize, path: PathBuf, duration: f64) {
        let frame = (self.time.min(duration - 1. / 24.) * 24.).floor() as u64;
        if self.busy[slot] || self.seen[slot] == Some((id, frame)) {
            return;
        }
        self.busy[slot] = true;
        self.seen[slot] = Some((id, frame));
        self.serial[slot] += 1;
        let serial = self.serial[slot];
        bus.do_work("Preview unavailable. Rebuild previews and retry.",move|bus|{
            let mut decoder=Command::new("ffmpeg")
                .args(["-nostdin","-v","error","-threads","1","-ss",&format!("{:.6}",frame as f64/24.),"-i"]).arg(&path)
                .args(["-vf","scale=640:360:force_original_aspect_ratio=decrease,pad=640:360:(ow-iw)/2:(oh-ih)/2","-frames:v","1","-threads","1","-pix_fmt","rgba","-f","rawvideo","-"])
                .stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
            let mut data=vec![0u8;640*360*4];
            let read=decoder.stdout.take().unwrap().read_exact(&mut data);
            let done=decoder.wait()?;
            read?;
            anyhow::ensure!(done.success(),"Preview unavailable.");
            let img=egui::ColorImage::from_rgba_unmultiplied([640,360],&data);
            let handle=bus.ctx.load_texture("review",img,egui::TextureOptions::LINEAR);
            bus.send(Message::PreviewFrame(slot,serial,handle));Ok(())
        })
    }
}
