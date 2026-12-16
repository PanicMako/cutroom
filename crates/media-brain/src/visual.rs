use super::{
    Probe,
    probe::{Decode, ffmpeg},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::BufRead,
    path::{Path, PathBuf},
    process::Command,
};

const W: usize = 160;
const H: usize = 90;
const N: usize = W * H;
mod subject;
mod typing;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Point {
    pub at: f64,
    pub x: f64,
    pub y: f64,
}
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Visual {
    pub frames: u64,
    pub cuts: Vec<u64>,
    /// Presentation seconds for each frame number in `cuts`. Earlier indexes
    /// only contain frame numbers and retain the previous average-rate mapping.
    #[serde(default)]
    pub cut_times: Vec<f64>,
    pub sharpness: f64,
    pub shake: f64,
    pub edge_density: f64,
    pub panel_edges: f64,
    pub static_fraction: f64,
    pub skin_fraction: f64,
    pub hash: u64,
    pub color: [f64; 3],
    pub contrast: f64,
    pub saturation: f64,
    pub warmth: f64,
    pub hard_cuts: u32,
    pub pans: u32,
    pub zooms: u32,
    pub text_fraction: f64,
    pub text_early: bool,
    pub text_y: f64,
    pub text_runs: f64,
    pub clicks: Vec<Point>,
    pub cursor: Vec<Point>,
    #[serde(default)]
    pub typing: Vec<crate::Span>,
    pub subject: Vec<Point>,
}

impl Visual {
    pub fn shots(&self, probe: &Probe) -> Vec<crate::Span> {
        if probe.fps <= 0. {
            return vec![];
        }
        let end = if probe.duration > 0. {
            probe.duration
        } else {
            self.frames as f64 / probe.fps
        };
        let mut start = 0.;
        let mut spans = Vec::with_capacity(self.cuts.len() + 1);
        for (i, &frame) in self.cuts.iter().enumerate() {
            let at = self
                .cut_times
                .get(i)
                .copied()
                .unwrap_or(frame as f64 / probe.fps);
            if at > start && at < end {
                spans.push(crate::Span { start, end: at });
                start = at;
            }
        }
        if end > start {
            spans.push(crate::Span { start, end });
        }
        spans
    }
}

// The encoder emits and flushes one numeric row before writing each frame.
// Preserve the demuxer's time base so rapid frames never round to the same
// nominal frame number. No second decode or full list of timestamps is needed.
fn timed_output(command: &mut Command, pipe: &str) {
    command.args([
        "-threads",
        "1",
        "-fps_mode",
        "passthrough",
        "-enc_time_base:v",
        "demux",
        "-stats_enc_pre",
        pipe,
        "-stats_enc_pre_fmt",
        "{n} {pts} {tb}",
    ]);
}

fn presentation_time(line: &str, expected: u64) -> Option<f64> {
    let mut fields = line.split_ascii_whitespace();
    let n = fields.next()?.parse::<u64>().ok()?;
    let pts = fields.next()?.parse::<i64>().ok()?;
    let (num, den) = fields.next()?.split_once('/')?;
    let num = num.parse::<u32>().ok()?;
    let den = den.parse::<u32>().ok()?;
    if n != expected || fields.next().is_some() || num == 0 || den == 0 || pts == i64::MIN {
        return None;
    }
    Some((pts as f64 * f64::from(num) / f64::from(den)).max(0.))
}

struct Stats {
    hist: [u32; 64],
    luma: Vec<u8>,
    edges: Vec<bool>,
    hash: u64,
    sharpness: f64,
    skin: f64,
    sat: f64,
    color: [f64; 3],
    contrast: f64,
    density: f64,
    panel_edges: f64,
    text_line: Option<(usize, usize)>,
    subject: (f64, f64),
}

fn frame_stats(frame: &[u8]) -> Stats {
    let mut hist = [0; 64];
    let mut color = [0_u64; 3];
    let mut sat = 0u64;
    let mut skin = 0;
    let mut luma = Vec::with_capacity(N);
    let mut squares = 0u64;
    let mut blocks = [0u32; 64];
    for (idx, pixel) in frame.as_chunks::<3>().0.iter().enumerate() {
        let (r, g, b) = (pixel[0], pixel[1], pixel[2]);
        let y = ((r as u32 * 77 + g as u32 * 150 + b as u32 * 29) >> 8) as u8;
        luma.push(y);
        squares += u64::from(y) * u64::from(y);
        hist[(((r >> 6) << 4) | ((g >> 6) << 2) | (b >> 6)) as usize] += 1;
        for (total, value) in color.iter_mut().zip(pixel) {
            *total += *value as u64;
        }
        sat += u64::from(r.max(g).max(b) - r.min(g).min(b));
        let (x, row) = (idx % W, idx / W);
        if (W / 4..W * 3 / 4).contains(&x)
            && (H / 8..H * 3 / 4).contains(&row)
            && r > 95
            && g > 40
            && b > 20
            && r > g
            && r > b
            && r - g > 15
            && g > b
            && b < 155
        {
            skin += 1;
        }
        blocks[(row * 8 / H) * 8 + x * 8 / W] += u32::from(y);
    }
    let mut edges = vec![false; N];
    let mut energy = 0u64;
    let mut count = 0;
    let mut center = (0., 0., 0.);
    let mut lines = [0; H];
    let mut vertical = [0usize; W];
    let mut horizontal = [0usize; H];
    for (row, line) in lines.iter_mut().enumerate().take(H - 1).skip(1) {
        for (col, vertical_edges) in vertical.iter_mut().enumerate().take(W - 1).skip(1) {
            let i = row * W + col;
            let dx = luma[i + 1].abs_diff(luma[i - 1]);
            let dy = luma[i + W].abs_diff(luma[i - W]);
            *vertical_edges += usize::from(dx > 30);
            horizontal[row] += usize::from(dy > 30);
            let lap = 4 * i32::from(luma[i])
                - i32::from(luma[i - 1])
                - i32::from(luma[i + 1])
                - i32::from(luma[i - W])
                - i32::from(luma[i + W]);
            energy += (lap * lap) as u64;
            if dx > 34 || dy > 34 {
                edges[i] = true;
                count += 1;
                let weight = if col > W / 6 && col < W * 5 / 6 {
                    1.
                } else {
                    0.35
                };
                center.0 += col as f64 * weight;
                center.1 += row as f64 * weight;
                center.2 += weight;
            }
            if col > W / 5 && col < W * 4 / 5 && luma[i].saturating_sub(luma[i - 1]) > 29 {
                *line += 1;
            }
        }
    }
    let text_line = (H / 6..H - 3)
        .filter(|&row| lines[row] >= 9 && lines[row + 1] >= 7)
        .max_by_key(|&row| lines[row])
        .map(|row| (row, lines[row]));
    let mean = luma.iter().map(|&y| y as u32).sum::<u32>() as f64 / N as f64;
    let hash = blocks.iter().enumerate().fold(0, |h, (i, &v)| {
        h | (((v as f64 > mean * N as f64 / 64.) as u64) << i)
    });
    let subject = if center.2 > 0. {
        (
            center.0 / center.2 / W as f64,
            center.1 / center.2 / H as f64,
        )
    } else {
        (0.5, 0.5)
    };
    Stats {
        hist,
        luma,
        edges,
        hash,
        sharpness: energy as f64 / N as f64,
        skin: skin as f64 / N as f64,
        sat: sat as f64 / (N * 255) as f64,
        color: color.map(|v| v as f64 / (N * 255) as f64),
        contrast: (squares as f64 / N as f64 - mean * mean).max(0.).sqrt() / 127.5,
        density: count as f64 / N as f64,
        panel_edges: (vertical.iter().filter(|&&n| n > H / 2).count()
            + horizontal.iter().filter(|&&n| n > W / 2).count()) as f64,
        text_line,
        subject,
    }
}

/// Sparse translational block matching. Require a material improvement over the
/// stationary hypothesis so a moving cursor does not count as camera movement.
fn displacement(a: &[u8], b: &[u8]) -> (i32, i32) {
    let error = |dx: i32, dy: i32| -> u32 {
        let mut sum = 0;
        for y in (6..H - 6).step_by(5) {
            for x in (7..W - 7).step_by(5) {
                let i = y * W + x;
                sum += u32::from(
                    a[i].abs_diff(b[(i as i32 + dx + dy * W as i32) as usize])
                        .min(80),
                );
            }
        }
        sum
    };
    let zero = error(0, 0);
    if zero < 1450 {
        return (0, 0);
    }
    let mut best = (zero, 0, 0);
    for y in -5..=5 {
        for x in -6..=6 {
            let e = error(x, y);
            if e < best.0 {
                best = (e, x, y)
            }
        }
    }
    if best.0 * 10 < zero * 7 {
        (best.1, best.2)
    } else {
        (0, 0)
    }
}

#[derive(Default)]
struct Trends {
    last_shift: (i32, i32),
    shake: f64,
    steady: u64,
    comparisons: u64,
    noise: f64,
    zoom_base: f64,
    last_zoom: f64,
    pan_frames: usize,
    lines: usize,
    rows: usize,
    runs: usize,
    prev_delta: usize,
    last_point: Option<Point>,
    last_change: Option<Point>,
    candidate: Option<(Point, usize)>,
    typing: typing::Typing,
}
impl Trends {
    fn compare(&mut self, v: &mut Visual, prev: &Stats, now: &Stats, t: f64) {
        let hist: f64 = prev
            .hist
            .iter()
            .zip(now.hist)
            .map(|(&a, b)| a.abs_diff(b))
            .sum::<u32>() as f64
            / (2 * N) as f64;
        let mut diff = 0u64;
        let mut changed = 0;
        let (mut x, mut y, mut edges) = (0, 0, 0);
        let mut bounds = [W, H, 0, 0];
        for i in 0..N {
            let delta = prev.luma[i].abs_diff(now.luma[i]);
            diff += u64::from(delta);
            edges += usize::from(prev.edges[i] != now.edges[i]);
            if delta > 24 {
                changed += 1;
                x += i % W;
                y += i / W;
                bounds[0] = bounds[0].min(i % W);
                bounds[1] = bounds[1].min(i / W);
                bounds[2] = bounds[2].max(i % W);
                bounds[3] = bounds[3].max(i / W);
            }
        }
        let avg = diff as f64 / (N * 255) as f64;
        let edge = edges as f64 / N as f64;
        let score = avg + 0.30 * hist + 0.30 * edge;
        let cut = score > (0.23_f64).max(self.noise * 3.6)
            && (hist > 0.32 || avg > 0.26)
            && v.cuts.last().is_none_or(|last| v.frames - last > 2);
        if cut {
            v.cuts.push(v.frames);
            v.cut_times.push(t);
            if avg > 0.16 {
                v.hard_cuts += 1;
            }
            self.last_shift = (0, 0);
            self.zoom_base = now.density;
            self.pan_frames = 0;
            self.typing = typing::Typing::default();
            self.candidate = None;
            self.last_change = None;
            return;
        }
        self.noise = 0.94 * self.noise + 0.06 * score;
        self.steady += (N - changed) as u64;
        self.comparisons += 1;
        let shift = displacement(&prev.luma, &now.luma);
        let accel = (shift.0 - self.last_shift.0).pow(2) + (shift.1 - self.last_shift.1).pow(2);
        self.shake += accel as f64;
        self.last_shift = shift;
        if shift.0.abs() >= 3 {
            self.pan_frames += 1;
            if self.pan_frames == 3 {
                v.pans += 1
            }
        } else {
            self.pan_frames = 0;
        }
        if self.zoom_base <= 0. {
            self.zoom_base = now.density
        }
        if now.density > self.zoom_base * 1.23 && t - self.last_zoom >= 0.5 {
            v.zooms += 1;
            self.last_zoom = t;
            self.zoom_base = now.density;
        }
        self.zoom_base = 0.98 * self.zoom_base + 0.02 * now.density;
        // A compact moving high-contrast region is a cursor candidate. A short
        // burst of pixel changes at rest marks click feedback, not a cut.
        if (2..=N / 28).contains(&changed) {
            let pt = Point {
                at: t,
                x: x as f64 / (changed * W) as f64,
                y: y as f64 / (changed * H) as f64,
            };
            let near = |q: &Point| (pt.x - q.x).hypot(pt.y - q.y) < 0.12;
            self.typing
                .sample(&pt, bounds, self.prev_delta < 2, &mut v.typing);
            if let Some((candidate, n)) = &mut self.candidate {
                if (pt.x - candidate.x).hypot(pt.y - candidate.y) < 0.04 {
                    *n += 1;
                    if *n >= 4 {
                        v.clicks.push(candidate.clone());
                        self.candidate = None;
                    }
                } else {
                    self.candidate = None;
                }
            }
            if t > 0.25
                && changed >= 28
                && self.prev_delta >= 8
                && changed * 2 > self.prev_delta * 3
                && self.last_change.as_ref().is_some_and(near)
                && v.clicks.last().is_none_or(|q| t - q.at > 0.35)
            {
                self.candidate = Some((pt.clone(), 0));
            }
            if self.last_point.as_ref().is_none_or(|p| t - p.at >= 0.08) {
                self.last_point = Some(pt.clone());
                v.cursor.push(pt.clone());
            }
            self.last_change = Some(pt);
        }
        self.prev_delta = changed;
    }
}
/// Read-only pass used by both the index and style analysis. Decoded images
/// live only for the current and previous frame.
pub fn analyze_visual(path: &Path, probe: &Probe) -> Result<Visual> {
    ensure!(
        probe.video_codec.is_some(),
        "Choose a file with a picture track."
    );
    let mut cmd = ffmpeg(path);
    // stderr carries only timing rows. Raw RGB frames use stdout.
    cmd.args(["-v", "quiet"]);
    timed_output(&mut cmd, "pipe:2");
    cmd.args([
        "-map",
        "0:v:0",
        "-an",
        "-vf",
        "scale=160:90:flags=area",
        "-pix_fmt",
        "rgb24",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    let (mut stream, mut timestamps) = Decode::with_timestamps(cmd)?;
    let mut row = String::new();
    let mut frame = vec![0; N * 3];
    let mut v = Visual::default();
    let mut prev = None;
    let mut trends = Trends::default();
    let mut votes = [0u64; 64];
    loop {
        let bytes = stream.read_block(&mut frame)?;
        if bytes == 0 {
            break;
        }
        ensure!(
            bytes == frame.len(),
            "The video ended within a frame. Check the source."
        );
        row.clear();
        timestamps.read_line(&mut row)?;
        let at = presentation_time(&row, v.frames)
            .context("Cannot read picture timing. Convert this source and try again.")?;
        let stats = frame_stats(&frame);
        if let Some(prev) = &prev {
            trends.compare(&mut v, prev, &stats, at);
        }
        if v.subject.last().is_none_or(|p| at - p.at >= 0.5) || v.cuts.last() == Some(&v.frames) {
            let (x, y) = subject::locate(&frame, &stats);
            v.subject.push(Point { at, x, y });
        }
        for (i, vote) in votes.iter_mut().enumerate() {
            *vote += (stats.hash >> i) & 1;
        }
        for (value, c) in v.color.iter_mut().zip(stats.color) {
            *value += c;
        }
        if let Some((row, runs)) = stats.text_line {
            trends.lines += 1;
            trends.rows += row;
            trends.runs += runs;
            v.text_early |= at < 3.;
        }
        v.sharpness += stats.sharpness;
        v.skin_fraction += stats.skin;
        v.saturation += stats.sat;
        v.edge_density += stats.density;
        v.panel_edges += stats.panel_edges;
        v.contrast += stats.contrast;
        v.frames += 1;
        prev = Some(stats);
    }
    ensure!(
        v.frames > 0,
        "Video contains no frames. Convert the source and try again."
    );
    let count = v.frames as f64;
    v.hash = votes
        .into_iter()
        .enumerate()
        .fold(0, |h, (i, n)| h | (u64::from(n * 2 > v.frames) << i));
    v.color = v.color.map(|x| x / count);
    v.warmth = v.color[0] - v.color[2];
    v.sharpness /= count;
    v.skin_fraction /= count;
    v.saturation /= count;
    v.contrast /= count;
    v.edge_density /= count;
    v.panel_edges /= count;
    v.shake = (trends.shake / trends.comparisons.max(1) as f64).sqrt();
    v.static_fraction = trends.steady as f64 / (trends.comparisons.max(1) as usize * N) as f64;
    v.text_fraction = trends.lines as f64 / count;
    v.text_y = trends.rows as f64 / (trends.lines.max(1) * H) as f64;
    v.text_runs = trends.runs as f64 / trends.lines.max(1) as f64;
    Ok(v)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Keyframe {
    pub at: f64,
    pub path: PathBuf,
}

fn cut_expression(cuts: &[u64]) -> String {
    match cuts {
        [] => "0".to_string(),
        [n] => format!("eq(n\\,{n})"),
        _ => {
            let (a, b) = cuts.split_at(cuts.len() / 2);
            format!("({}+{})", cut_expression(a), cut_expression(b))
        }
    }
}

pub(crate) fn keyframes(
    path: &Path,
    folder: &Path,
    visual: &Visual,
    probe: &Probe,
) -> Result<Vec<Keyframe>> {
    fs::create_dir_all(folder)?;
    // Sample the first frame at or after each three-second boundary. Select
    // by time for periodic samples and by exact decoded frame number for cuts.
    let mut expr = "not(n)".to_owned();
    if probe.fps > 0. {
        expr.push_str(r"+gt(floor(t/3)\,floor(prev_t/3))");
    }
    if !visual.cuts.is_empty() {
        expr.push('+');
        expr.push_str(&cut_expression(&visual.cuts));
    }
    let filter = format!("select={expr},scale=320:180:force_original_aspect_ratio=decrease");
    let mut command = ffmpeg(path);
    command.args(["-map", "0:v:0", "-an"]);
    // Pass ordinary expressions directly for compatibility with older FFmpeg.
    // A filter script avoids OS argument limits on very long recordings.
    let script;
    if filter.len() > 24_000 {
        script = tempfile::NamedTempFile::new_in(folder)?;
        fs::write(script.path(), filter)?;
        command.arg("-/filter:v").arg(script.path());
    } else {
        command.arg("-vf").arg(filter);
    }
    timed_output(&mut command, "pipe:1");
    let output = command
        .args(["-q:v", "3", "-y"])
        .arg(folder.join("%06d.jpg"))
        .output()?;
    ensure!(
        output.status.success() && !output.stdout.is_empty(),
        "Cannot sample keyframes. Install a current FFmpeg build and retry."
    );
    std::str::from_utf8(&output.stdout)?
        .lines()
        .enumerate()
        .map(|(i, row)| {
            let file = folder.join(format!("{:06}.jpg", i + 1));
            ensure!(file.metadata()?.len() > 0, "A sampled frame was empty.");
            Ok(Keyframe {
                at: presentation_time(row, i as u64).context("Cannot read the keyframe time.")?,
                path: file,
            })
        })
        .collect()
}

#[test]
fn changing_all_pixels_counts_as_a_cut() {
    let mut trends = Trends::default();
    let mut v = Visual {
        frames: 3,
        ..Visual::default()
    };
    trends.compare(
        &mut v,
        &frame_stats(&vec![4; N * 3]),
        &frame_stats(&vec![230; N * 3]),
        0.125,
    );
    assert_eq!(v.cuts, [3]);
    assert_eq!(v.cut_times, [0.125]);
}

#[test]
fn frame_clock_rejects_missing_or_out_of_order_samples() {
    assert_eq!(presentation_time("7 90090 1/90000\r\n", 7), Some(1.001));
    for row in [
        "",
        "6 90 1/90",
        "7 N/A 1/90",
        "7 90 0/90",
        "7 90 1/0",
        "7 90 1/90 extra",
    ] {
        assert_eq!(presentation_time(row, 7), None, "{row}");
    }
}

#[test]
fn earlier_indexes_can_reopen_without_a_cut_clock() -> Result<()> {
    let mut data = serde_json::to_value(Visual {
        frames: 60,
        cuts: vec![12, 42],
        ..Default::default()
    })?;
    data.as_object_mut().unwrap().remove("cut_times");
    let old: Visual = serde_json::from_value(data)?;
    let spans = old.shots(&Probe {
        duration: 2.5,
        fps: 24.,
        ..Default::default()
    });
    assert_eq!(spans.len(), 3);
    assert_eq!((spans[0].start, spans[0].end), (0., 0.5));
    assert_eq!((spans[1].start, spans[1].end), (0.5, 1.75));
    assert_eq!((spans[2].start, spans[2].end), (1.75, 2.5));
    Ok(())
}

#[test]
fn long_shoot_selects_every_cut_and_interval_without_filter_depth_overflow() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let movie = tmp.path().join("long.mp4");
    let generated = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=64x36:r=1:d=601",
            "-threads",
            "1",
            "-c:v",
            "libx264",
        ])
        .arg(&movie)
        .status()?;
    assert!(generated.success());
    let probe = crate::probe(&movie)?;
    let visual = Visual {
        frames: 601,
        cuts: (1..600).step_by(4).collect(),
        ..Default::default()
    };
    let list = keyframes(&movie, tmp.path(), &visual, &probe)?;
    let expected = (0..601)
        .filter(|i| i % 3 == 0 || i % 4 == 1)
        .map(|i| i as f64)
        .collect::<Vec<_>>();
    assert_eq!(list.into_iter().map(|f| f.at).collect::<Vec<_>>(), expected);
    Ok(())
}
