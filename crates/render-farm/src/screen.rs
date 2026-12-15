//! Non-destructive screen cutaways. Process only the selected trim and
//! reuse the same derived source for all three layouts. The original and
//! the dialogue track are untouched. All source times in the EDL remain
//! relative to the original recording.
mod cursor;
use crate::Queue;
use anyhow::{Context, Result, ensure};
use media_brain::{Media, Probe, Span, Visual};
use planner::{Clip, Reframe};
use project::Project;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

#[derive(Debug, Serialize, Deserialize)]
pub struct Analysis {
    pub media_id: String,
    pub sha256: String,
    pub start_s: f64,
    pub end_s: f64,
    pub fps: f64,
    pub frames: usize,
    pub smoothed_frames: usize,
    pub retimed_frames: usize,
    pub ramps: Vec<Span>,
}
impl Analysis {
    fn changed(&self) -> bool {
        self.smoothed_frames > 0 || self.retimed_frames > 0
    }
}

/// Accelerate the keystrokes and gently hold the finished text, returning
/// to normal speed at each boundary. The derivative stays positive so no
/// frame can run backwards. Do not cross a click or speech cue.
fn schedule(visual: &Visual, clip: &Clip, fps: f64, spoken: bool) -> (Vec<usize>, Vec<Span>) {
    let frames = (clip.duration() * fps).round().max(1.) as usize;
    let mut clock: Vec<usize> = (0..frames).collect();
    let mut ramps = vec![];
    if spoken {
        return (clock, ramps);
    }
    for span in &visual.typing {
        let start = clip.in_s.max(span.start);
        let end = clip.out_s.min(span.end);
        if end - start < 0.50
            || visual
                .clicks
                .iter()
                .any(|p| (start - 0.3..=end + 0.3).contains(&p.at))
        {
            continue;
        }
        let lo = ((start - clip.in_s) * fps).round() as usize;
        let hi = (((end - clip.in_s) * fps).round() as usize).min(frames - 1);
        if hi <= lo + 3 {
            continue;
        }
        let width = (hi - lo) as f64;
        for (i, frame) in clock[lo..=hi].iter_mut().enumerate() {
            let t = i as f64 / width;
            *frame = lo
                + ((t + 0.14 * (1. - (t * std::f64::consts::TAU).cos())) * width).round() as usize;
        }
        ramps.push(Span { start, end });
    }
    (clock, ramps)
}

pub(crate) struct Prepared {
    pub path: PathBuf,
    pub clock: Vec<usize>,
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

struct Job<'a> {
    media: &'a Media,
    source: &'a Probe,
    file: &'a Path,
    clip: &'a Clip,
    fps: f64,
    queue: &'a Queue,
}
impl Job<'_> {
    fn transcode(&self, movie: &Path, clock: &[usize]) -> Result<usize> {
        let (width, height) = (self.source.width as usize, self.source.height as usize);
        let screen = cursor::Screen {
            visual: &self.media.visual,
            width,
            height,
        };
        let n = clock.len();
        let size = width * height * 3;
        let rate = self.fps.to_string();
        let mut decoder = Process(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-threads",
                    "2",
                    "-filter_threads",
                    "1",
                    "-protocol_whitelist",
                    "file,pipe",
                    "-ss",
                    &self.clip.in_s.to_string(),
                    "-i",
                ])
                .arg(self.file)
                .args([
                    "-map",
                    "0:v:0",
                    "-an",
                    "-vf",
                    &format!("fps={rate}:start_time=0,tpad=stop_mode=clone:stop_duration=1"),
                    "-frames:v",
                    &n.to_string(),
                    "-pix_fmt",
                    "rgb24",
                    "-f",
                    "rawvideo",
                    "pipe:1",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
        );
        let mut encoder = Process(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-filter_threads",
                    "1",
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgb24",
                    "-s",
                    &format!("{width}x{height}"),
                    "-r",
                    &rate,
                    "-i",
                    "pipe:0",
                    "-an",
                    "-c:v",
                    "libx264",
                    "-crf",
                    "14",
                    "-threads",
                    "2",
                    "-preset",
                    "veryfast",
                    "-pix_fmt",
                    "yuv420p",
                    "-movflags",
                    "+faststart",
                    "-f",
                    "mp4",
                    "-y",
                ])
                .arg(movie)
                .stdin(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
        );
        let mut raw = decoder
            .0
            .stdout
            .take()
            .context("Check the video decoder.")?;
        let mut dest = encoder.0.stdin.take().context("Check the video encoder.")?;
        // A short window permits temporal inpainting. Limit each job's ring
        // buffer even on very large desktops.
        let radius = ((self.fps * 0.13).round() as usize)
            .clamp(1, 6)
            .min((80 * 1024 * 1024 / size).max(1));
        let mut window = VecDeque::<Vec<u8>>::new();
        let mut start = 0;
        let mut smoothed = 0;
        let mut output = vec![0; size];
        let mut target = 0;
        for frame in 0..n {
            self.queue.control.check()?;
            while start + window.len() <= (frame + radius).min(n - 1) {
                let mut buffer = if start + radius < frame {
                    start += 1;
                    window.pop_front().unwrap()
                } else {
                    vec![0; size]
                };
                raw.read_exact(&mut buffer)
                    .context("The screen capture is incomplete.")?;
                window.push_back(buffer);
            }
            if clock.get(target) != Some(&frame) {
                continue;
            }
            let current = &window[frame - start];
            output.copy_from_slice(current);
            if frame >= radius && frame + radius < n {
                let time = self.clip.in_s + frame as f64 / self.fps;
                smoothed += usize::from(screen.stabilize(
                    time,
                    &window[frame - start - radius],
                    current,
                    &window[frame - start + radius],
                    &mut output,
                ));
            }
            while clock.get(target) == Some(&frame) {
                dest.write_all(&output)?;
                target += 1;
            }
        }
        drop(dest);
        drop(raw);
        ensure!(
            target == n && decoder.0.wait()?.success() && encoder.0.wait()?.success(),
            "Could not polish the recording. Check the source or turn off screen polish."
        );
        Ok(smoothed)
    }
}

pub(crate) fn prepare(
    project: &Project,
    media: &Media,
    clip: &Clip,
    preview: bool,
    fps: f64,
    queue: &Queue,
) -> Result<Option<Prepared>> {
    if clip.reframe != Reframe::FollowCursor
        || !clip.picture()
        || clip.speed != 1.
        || clip.duration() < 0.35
        || (media.visual.cursor.len() < 4 && media.visual.typing.is_empty())
    {
        return Ok(None);
    }
    let file = media.source(preview);
    let source = if file == media.path {
        media.probe.clone()
    } else {
        media_brain::probe(file)?
    };
    // Preserve full resolution and the original color path if this source
    // cannot be safely transformed by the 8-bit screen compositor.
    if source.width % 2 != 0
        || source.height % 2 != 0
        || source.width < 32
        || source.height < 32
        || u64::from(source.width) * u64::from(source.height) > 12_000_000
    {
        return Ok(None);
    }
    let speech = media
        .words
        .iter()
        .any(|w| w.start < clip.out_s && w.end > clip.in_s);
    let (clock, ramps) = schedule(&media.visual, clip, fps, speech);
    let key = hex::encode(Sha256::digest(serde_json::to_vec(&(
        "screen-1",
        &media.id,
        &media.sha256,
        source.width,
        source.height,
        clip.in_s,
        clip.out_s,
        fps,
        file != media.path,
        &media.visual.cursor,
        &media.visual.clicks,
        &ramps,
    ))?));
    let dir = project.scoped(Path::new("craft/screen"))?;
    fs::create_dir_all(&dir)?;
    let movie = dir.join(format!("{key}.mp4"));
    let info = dir.join(format!("{key}.json"));
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(format!("{key}.lock")))?;
    lock.lock()?;
    queue.control.check()?;
    if let Ok(data) = fs::read(&info)
        && let Ok(analysis) = serde_json::from_slice::<Analysis>(&data)
    {
        if !analysis.changed() {
            return Ok(None);
        }
        if movie.is_file() {
            return Ok(Some(Prepared { path: movie, clock }));
        }
    }
    let tmp = tempfile::NamedTempFile::new_in(&dir)?;
    let job = Job {
        media,
        source: &source,
        file,
        clip,
        fps,
        queue,
    };
    let smoothed_frames = job.transcode(tmp.path(), &clock)?;
    let analysis = Analysis {
        media_id: media.id.clone(),
        sha256: media.sha256.clone(),
        start_s: clip.in_s,
        end_s: clip.out_s,
        fps,
        frames: clock.len(),
        smoothed_frames,
        retimed_frames: clock.iter().enumerate().filter(|(i, n)| *i != **n).count(),
        ramps,
    };
    if analysis.changed() {
        let rendered = media_brain::probe(tmp.path())?;
        ensure!(
            rendered.width == source.width
                && rendered.height == source.height
                && (rendered.duration - clip.duration()).abs() <= 1. / fps,
            "Check the timing of the prepared screen capture."
        );
        tmp.persist(&movie)?;
    }
    project::save_json(&info, &analysis)?;
    Ok(analysis
        .changed()
        .then_some(Prepared { path: movie, clock }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use planner::{Track, Transition};
    fn cut() -> Clip {
        Clip {
            media_id: "recording".into(),
            in_s: 1.,
            out_s: 4.,
            track: Track::BRoll,
            offset_s: 0.,
            reframe: Reframe::FollowCursor,
            punch_in: 1.,
            gain_db: 0.,
            speed: 1.,
            transition_in: Transition::Cut,
        }
    }
    #[test]
    fn typed_text_accelerates_without_changing_the_beat_or_retiming_speech() {
        let mut v = Visual {
            typing: vec![Span {
                start: 1.25,
                end: 3.75,
            }],
            ..Default::default()
        };
        let (map, spans) = schedule(&v, &cut(), 24., false);
        assert_eq!(spans.len(), 1);
        assert_eq!(map.len(), 72);
        assert_eq!((map[0], map[71]), (0, 71));
        assert!(map.windows(2).all(|w| w[0] <= w[1] && w[1] - w[0] <= 2));
        assert!(map[36] > 48);
        assert_eq!(
            schedule(&v, &cut(), 24., true).0,
            (0..72).collect::<Vec<_>>()
        );
        v.clicks.push(media_brain::Point {
            at: 2.,
            x: 0.4,
            y: 0.3,
        });
        assert!(schedule(&v, &cut(), 24., false).1.is_empty());
    }

    #[test]
    fn a_recorded_line_is_detected_and_typed_sooner_in_the_movie() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let p = Project::create(tmp.path(), Default::default())?;
        let path = p.root.join("media/typed.mp4");
        // Twelve persistent white strokes appear at four-frame intervals.
        let filter = (0..12)
            .map(|i| {
                format!(
                    "drawbox=x={}:y=84:w=4:h=12:color=white:t=fill:enable='gte(n,{})'",
                    62 + i * 10,
                    36 + i * 4,
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let result = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=black:s=320x180:r=24:d=5",
                "-vf",
                &filter,
                "-c:v",
                "libx264",
                "-threads",
                "1",
                "-crf",
                "12",
            ])
            .arg(&path)
            .status()?;
        assert!(result.success());
        let probe = media_brain::probe(&path)?;
        let visual = media_brain::analyze_visual(&path, &probe)?;
        assert_eq!(visual.typing.len(), 1);
        assert!(visual.typing[0].start < 1.55 && visual.typing[0].end > 3.25);
        let digest = media_brain::hash(&path)?;
        let media = Media {
            id: cut().media_id,
            path: path.clone(),
            sha256: digest.clone(),
            bin: media_brain::Bin::ScreenRecording,
            probe,
            visual,
            audio: Default::default(),
            flags: Default::default(),
            words: vec![],
            frames: vec![],
            proxy: None,
            description: String::new(),
        };
        let prepared = prepare(&p, &media, &cut(), false, 24., &Queue::default())?.unwrap();
        assert_eq!(media_brain::hash(&path)?, digest);
        let analysis: Analysis =
            serde_json::from_slice(&fs::read(prepared.path.with_extension("json"))?)?;
        assert!(analysis.retimed_frames > 20);
        assert_eq!(media_brain::probe(&prepared.path)?.duration, 3.);
        let strokes = |file: &Path, at: &str| -> Result<usize> {
            let out = Command::new("ffmpeg")
                .args(["-v", "error", "-ss", at, "-i"])
                .arg(file)
                .args([
                    "-frames:v",
                    "1",
                    "-pix_fmt",
                    "gray",
                    "-f",
                    "rawvideo",
                    "pipe:1",
                ])
                .output()?;
            assert!(out.status.success() && out.stdout.len() == 320 * 180);
            Ok((0..12)
                .filter(|i| out.stdout[90 * 320 + 63 + i * 10] > 180)
                .count())
        };
        assert!(strokes(&prepared.path, "1.5")? >= strokes(&path, "2.5")? + 2);
        assert_eq!(strokes(&prepared.path, "2.9")?, 12);
        Ok(())
    }
}
