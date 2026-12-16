//! Draw the timeline directly from clip offsets, caption cues and the audio
//! of the approved mix. Decoding is bounded and never runs on the UI thread.
use super::*;
use std::{
    io::Read,
    path::Path,
    process::Stdio,
    sync::{Arc, OnceLock, Weak},
};

#[derive(Default)]
pub(super) struct Waveform {
    path: PathBuf,
    peaks: Arc<OnceLock<Vec<f32>>>,
}

impl Waveform {
    pub(super) fn load(&mut self, ctx: &egui::Context, path: PathBuf, total: f64) {
        if self.path == path {
            return;
        }
        self.path = path.clone();
        self.peaks = Arc::default();
        let dest = Arc::downgrade(&self.peaks);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let data = decode(&path, total, &dest);
            if let Some(owned) = dest.upgrade() {
                let _ = owned.set(data.unwrap_or_default());
                ctx.request_repaint();
            }
        });
    }
}
const SAMPLE_HZ: usize = 8000;
const BUCKETS: usize = 1200;

fn decode(path: &Path, duration: f64, dest: &Weak<OnceLock<Vec<f32>>>) -> Option<Vec<f32>> {
    let mut sound = project::ffmpeg()
        .args(["-nostdin", "-loglevel", "error", "-threads", "1", "-i"])
        .arg(path)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            &SAMPLE_HZ.to_string(),
            "-f",
            "s16le",
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pcm = sound.stdout.take()?;
    let stride = ((duration * SAMPLE_HZ as f64) / BUCKETS as f64)
        .ceil()
        .max(1.) as usize;
    let mut peaks = vec![0f32; BUCKETS];
    let mut scratch = [0u8; 8192];
    let mut offset = 0;
    let mut pending = None;
    while dest.strong_count() > 0 && offset < stride * BUCKETS {
        let Ok(n) = pcm.read(&mut scratch) else { break };
        if n == 0 {
            break;
        }
        for &byte in &scratch[..n] {
            if let Some(low) = pending.take() {
                let Some(bucket) = peaks.get_mut(offset / stride) else {
                    break;
                };
                *bucket =
                    bucket.max(i16::from_le_bytes([low, byte]).unsigned_abs() as f32 / 32768.);
                offset += 1;
            } else {
                pending = Some(byte);
            }
        }
    }
    drop(pcm);
    let _ = sound.kill();
    let _ = sound.wait();
    peaks.truncate(offset.div_ceil(stride));
    Some(peaks)
}

impl Studio {
    pub(super) fn tracks(&mut self, ui: &mut Ui, plan: &EditPlan, compact: bool) {
        let t = self.t;
        let (r, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let total = plan.duration();
        let rail = if compact { 77. } else { 95. };
        let r = r.shrink2(vec2(3., 0.));
        let left = r.left() + rail;
        let width = (r.right() - left).max(1.);
        self.workspace.ruler = Some(Rect::from_min_max(pos2(left, r.top()), r.max));
        if (resp.clicked() || resp.dragged() || resp.is_pointer_button_down_on())
            && let Some(point) = resp.interact_pointer_pos()
            && (point.x >= left || resp.dragged())
        {
            self.player.playing = false;
            self.workspace.covers.show_saved = false;
            self.player
                .seek(((point.x - left) / width).clamp(0., 1.) as f64 * (total - 0.0001));
        }
        let to_x = |time: f64| left + (time / total).clamp(0., 1.) as f32 * width;
        let cursor = to_x(self.player.time);
        let p = ui.painter();
        let row = |top: f32, height: f32| Rect::from_min_size(pos2(left, top), vec2(width, height));
        let video = row(
            r.top() + if compact { 19. } else { 24. },
            if compact { 39. } else { 57. },
        );
        let cues = row(video.bottom() + 5., if compact { 20. } else { 25. });
        let sound = Rect::from_min_max(pos2(left, cues.bottom() + 5.), r.max);
        let titles = self.persona == 2;
        for (track, title, glyph) in [
            (video, "Video", Icon::Video),
            (
                cues,
                if titles { "Titles" } else { "Captions" },
                if titles { Icon::Motion } else { Icon::Comment },
            ),
            (sound, "Mix", Icon::Sound),
        ] {
            p.rect_filled(track, 2, t.rail);
            icon(p, pos2(r.left() + 8., track.center().y), 15., glyph, t.dim);
            p.text(
                pos2(r.left() + 21., track.center().y),
                Align2::LEFT_CENTER,
                title,
                bold(if compact { 11. } else { 12. }),
                t.muted,
            );
        }
        let divisions = (width / 90.).floor().clamp(3., 16.) as usize;
        let step = [
            0.25, 0.5, 1., 2., 3., 5., 10., 15., 30., 60., 120., 300., 600., 1200., 3600., 7200.,
        ]
        .into_iter()
        .find(|s| total / s <= divisions as f64)
        .unwrap_or(7200.);
        for i in 0..=(total / step * 4.).floor() as usize {
            let seconds = i as f64 * step / 4.;
            let x = to_x(seconds);
            if i % 4 == 0 && x < r.right() - 34. {
                let value = if step < 1. {
                    format!("{seconds:.2}")
                } else {
                    duration(seconds)
                };
                p.text(
                    pos2(x, r.top() + 6.),
                    Align2::LEFT_CENTER,
                    value,
                    egui::FontId::monospace(11.),
                    t.dim,
                );
            } else {
                p.vline(x, r.top() + 6. ..=video.top() - 5., Stroke::new(1., t.edge));
            }
        }
        let mut hovered_cue = None;
        let mut label = |rect: Rect, at: f64, end: f64, text: &str| {
            let mut rect = rect;
            rect.min.x = to_x(at) + 1.;
            rect.max.x = to_x(end) - 1.;
            if rect.width() < 1. {
                return;
            }
            p.rect_filled(rect, 2, t.violet.gamma_multiply(0.19));
            if resp.hover_pos().is_some_and(|point| rect.contains(point)) {
                hovered_cue = Some(text.to_owned());
            }
            if rect.width() > 26. {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    text.replace('\n', " "),
                    regular(11.),
                    t.violet,
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 14.);
                let galley = p.layout_job(job);
                p.galley(
                    rect.left_center() + vec2(7., -galley.size().y / 2.),
                    galley,
                    t.violet,
                );
            }
        };
        for (at, beat) in plan.timeline() {
            let mut rect = video;
            rect.min.x = to_x(at) + 1.;
            rect.max.x = to_x(at + beat.duration_s) - 1.;
            if rect.width() < 1. {
                continue;
            }
            let active = self.player.time >= at && self.player.time < at + beat.duration_s;
            if let Some(tex) = beat
                .clips
                .iter()
                .filter(|c| c.picture())
                .find_map(|c| self.pictures.get(&c.media_id))
            {
                image(ui, tex, rect, 2);
            } else {
                p.rect_filled(rect, 2, t.well);
            }
            p.rect_filled(
                rect,
                2,
                Color32::from_black_alpha(if active { 18 } else { 72 }),
            );
            if active {
                p.rect_stroke(rect, 2, Stroke::new(2., t.accent), StrokeKind::Inside);
            }
            let text = beat_name(beat.role);
            let width = p
                .layout_no_wrap(text.to_owned(), bold(11.), t.text)
                .size()
                .x
                + 16.;
            if rect.width() >= width + 9. {
                let chip =
                    Rect::from_min_size(rect.left_bottom() + vec2(5., -24.), vec2(width, 19.));
                p.rect_filled(chip, 2, Color32::from_black_alpha(175));
                p.text(
                    chip.center(),
                    Align2::CENTER_CENTER,
                    text,
                    bold(11.),
                    Color32::WHITE,
                );
            }
            if titles {
                for g in &beat.motion_graphics {
                    label(cues, at + g.at_s, at + g.at_s + g.duration_s, &g.text);
                }
            } else if beat.captions {
                for cue in &beat.cues {
                    label(cues, at + cue.at_s, at + cue.end_s, &cue.text);
                }
            }
        }
        if let Some(peaks) = self
            .workspace
            .wave
            .peaks
            .get()
            .filter(|peaks| !peaks.is_empty())
        {
            let bars = ((width - 6.) / 3.).floor().max(1.) as usize;
            let color = if t.light {
                rgb("13745F")
            } else {
                rgb("75DBBB")
            };
            p.rect_filled(sound, 2, color.gamma_multiply(0.13));
            for i in 0..bars {
                let offset = i * peaks.len() / bars;
                let until = ((i + 1) * peaks.len() / bars).max(offset + 1);
                let peak = peaks[offset..until].iter().copied().fold(0., f32::max);
                let amp = (peak.sqrt() * (sound.height() * 0.5 - 2.)).max(0.7);
                let x = left + 4. + 3. * i as f32;
                p.vline(
                    x,
                    sound.center().y - amp..=sound.center().y + amp,
                    Stroke::new(1.7, color),
                );
            }
        } else {
            p.text(
                sound.center(),
                Align2::CENTER_CENTER,
                if self.workspace.wave.peaks.get().is_some() {
                    "No audio waveform"
                } else if self.approved {
                    "Reading mix…"
                } else {
                    "Audio appears after preview"
                },
                regular(11.),
                t.dim,
            );
        }
        if let Some(pos) = resp.hover_pos().filter(|pos| pos.x >= left) {
            p.vline(pos.x, video.top()..=r.bottom(), Stroke::new(1., t.muted));
            let time = ((pos.x - left) / width).clamp(0., 1.) as f64 * total;
            let mut tip = timecode(time);
            if let Some(cue) = hovered_cue {
                tip.push_str("  ·  ");
                tip.push_str(&cue);
            }
            resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
                .on_hover_text_at_pointer(tip);
        }
        p.vline(
            cursor,
            r.top() + 12. ..=r.bottom() + 2.,
            Stroke::new(2., t.accent),
        );
        p.circle_filled(pos2(cursor, r.top() + 11.), 4.5, t.accent);
    }
}
