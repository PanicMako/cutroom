//! Two bounded video streams share a single playhead. Re-seeking or leaving
//! Review drops the old receivers so obsolete frames can never replace the cut.
use crate::{
    audio::Playback,
    worker::{Bus, Message},
};
use egui::TextureHandle;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    sync::mpsc::{self, Receiver},
    thread,
    time::Instant,
};

const FPS: f64 = 24.;
const SIZE: [usize; 2] = [640, 360];
struct Picture {
    id: usize,
    index: u64,
    streaming: bool,
    next: u64,
    rx: Receiver<egui::ColorImage>,
}
impl Picture {
    fn new(bus: &Bus, path: &Path, id: usize, index: u64, streaming: bool) -> Self {
        // Each pane may buffer at most three RGBA frames. The decoder blocks on
        // the channel until the display consumes one, including in background.
        let (tx, rx) = mpsc::sync_channel(3);
        let bus = bus.clone();
        let path = path.to_owned();
        thread::spawn(move || {
            let mut command = project::ffmpeg();
            command.args(["-nostdin","-v","error","-threads","1","-protocol_whitelist","file,pipe","-ss",&format!("{:.6}",index as f64 / FPS),"-i"]).arg(path)
                .args(["-an","-vf","fps=24,scale=640:360:force_original_aspect_ratio=decrease,pad=640:360:(ow-iw)/2:(oh-ih)/2","-threads","1"]);
            if !streaming {
                command.args(["-frames:v", "1"]);
            }
            let run = command
                .args(["-pix_fmt", "rgba", "-f", "rawvideo", "-"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut decoder) = run else {
                bus.send(Message::Info(
                    "The preview decoder could not start. Install FFmpeg and retry.".into(),
                ));
                return;
            };
            let mut reader = decoder.stdout.take().unwrap();
            let mut data = vec![0u8; SIZE[0] * SIZE[1] * 4];
            let mut any = false;
            while reader.read_exact(&mut data).is_ok() {
                any = true;
                let image = egui::ColorImage::from_rgba_unmultiplied(SIZE, &data);
                if tx.send(image).is_err() {
                    break;
                }
                bus.ctx.request_repaint();
            }
            drop(reader);
            let _ = decoder.kill();
            let _ = decoder.wait();
            if !any {
                bus.send(Message::Info(
                    "The preview frame is unavailable. Refresh the preview in Review.".into(),
                ));
            }
        });
        Self {
            id,
            index,
            streaming,
            next: index,
            rx,
        }
    }
    fn accepts(&self, id: usize, frame: u64, streaming: bool) -> bool {
        self.id == id
            && self.streaming == streaming
            && if streaming {
                frame >= self.index && frame + 1 >= self.next && frame <= self.next + 10
            } else {
                frame == self.index
            }
    }
    fn advance(&mut self, frame: u64) -> Option<egui::ColorImage> {
        let mut latest = None;
        while self.next <= frame {
            let Ok(image) = self.rx.try_recv() else {
                break;
            };
            latest = Some(image);
            self.next += 1;
        }
        latest
    }
}

pub struct Player {
    pub time: f64,
    pub playing: bool,
    pub muted: bool,
    pub second: usize,
    pub compare: bool,
    pub frames: [Option<TextureHandle>; 2],
    video: [Option<Picture>; 2],
    audio: Option<Playback>,
    last: Instant,
    last_seek: Instant,
}
impl Default for Player {
    fn default() -> Self {
        Self {
            time: 0.6,
            playing: false,
            muted: false,
            second: 1,
            compare: true,
            frames: [None, None],
            video: [None, None],
            audio: None,
            last: Instant::now(),
            last_seek: Instant::now(),
        }
    }
}
impl Player {
    pub fn reset(&mut self) {
        *self = Self {
            muted: self.muted,
            ..Self::default()
        };
    }
    pub fn suspend(&mut self) {
        self.playing = false;
        self.audio = None;
        self.video = [None, None];
    }
    pub fn seek(&mut self, time: f64) {
        self.time = time.max(0.);
        self.audio = None;
        self.last = Instant::now();
    }
    pub fn update(&mut self, duration: f64) {
        let now = Instant::now();
        if self.playing {
            let position = self.audio.as_ref().and_then(Playback::position);
            self.time =
                position.unwrap_or_else(|| self.time + (now - self.last).as_secs_f64().min(0.10));
            if self.time >= duration {
                self.seek(0.);
            }
        } else {
            self.audio = None;
        }
        if !self.compare {
            self.video[1] = None;
        }
        self.last = now;
    }
    pub fn listen(&mut self, bus: &Bus, path: &Path) {
        if self.playing && !self.muted {
            if self.audio.as_ref().is_none_or(|audio| audio.source != path) {
                self.audio = Some(Playback::start(path.to_owned(), self.time, bus.clone()));
            }
        } else {
            self.audio = None;
        }
    }
    pub fn request(&mut self, bus: &Bus, slot: usize, id: usize, path: PathBuf, duration: f64) {
        if slot == 0 {
            self.listen(bus, &path);
        }
        let frame = (self.time.min(duration - 1. / FPS) * FPS).floor().max(0.) as u64;
        let stream = &mut self.video[slot];
        if stream
            .as_ref()
            .is_none_or(|v| !v.accepts(id, frame, self.playing))
        {
            // Coalesce high-frequency drag events. The last requested frame
            // is always decoded when the pointer comes to rest.
            if !self.playing
                && stream.as_ref().is_some_and(|v| v.id == id && !v.streaming)
                && self.last_seek.elapsed().as_millis() < 30
            {
                bus.ctx
                    .request_repaint_after(std::time::Duration::from_millis(15));
                return;
            }
            if stream.as_ref().is_some_and(|v| v.id != id) {
                self.frames[slot] = None;
            }
            if slot == 0 {
                self.last_seek = Instant::now();
            }
            *stream = Some(Picture::new(bus, &path, id, frame, self.playing));
        }
        if let Some(image) = stream.as_mut().and_then(|s| s.advance(frame)) {
            if let Some(tex) = &mut self.frames[slot] {
                tex.set(image, egui::TextureOptions::LINEAR);
            } else {
                self.frames[slot] = Some(bus.ctx.load_texture(
                    "review",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
    }
}

#[test]
fn old_video_frames_are_never_accepted_after_scrubbing_or_changing_versions() {
    let (tx, rx) = mpsc::sync_channel(3);
    let mut stream = Picture {
        id: 1,
        index: 12,
        next: 12,
        streaming: true,
        rx,
    };
    for color in [egui::Color32::BLACK, egui::Color32::WHITE] {
        tx.send(egui::ColorImage::filled([1, 1], color)).unwrap();
    }
    assert!(stream.accepts(1, 13, true));
    assert_eq!(stream.advance(13).unwrap().pixels[0], egui::Color32::WHITE);
    assert!(!stream.accepts(1, 12, true));
    assert!(!stream.accepts(1, 13, false));
    assert!(!stream.accepts(2, 13, true));
    assert!(!stream.accepts(1, 30, true));
}
