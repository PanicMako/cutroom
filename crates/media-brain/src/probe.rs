use crate::{MediaKind, kind};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{BufReader, Read},
    path::Path,
    process::{Child, ChildStderr, Command, Stdio},
};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Probe {
    pub container: String,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    /// The usable video range, or audio range for sound-only material.
    pub duration: f64,
    /// Container length may include codec padding beyond the last frame.
    #[serde(default)]
    pub container_duration: Option<f64>,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    pub rotation: i64,
    pub channels: usize,
    pub rate: u32,
}
impl Probe {
    pub fn needs_proxy(&self) -> bool {
        self.fps > 0.
            && (self.width.max(self.height) > 1920
                || self.width.min(self.height) > 1080
                || matches!(
                    self.video_codec.as_deref(),
                    Some("av1" | "hevc" | "vp9" | "h266" | "dnxhd")
                ))
    }
}
pub fn probe(path: &Path) -> Result<Probe> {
    let out = project::ffprobe()
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-print_format",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(path)
        .output()
        .context("Install FFmpeg with ffprobe to inspect media.")?;
    ensure!(
        out.status.success(),
        "A source could not be opened. Check the file and its permissions."
    );
    let v: Value = serde_json::from_slice(&out.stdout)?;
    let streams = v["streams"]
        .as_array()
        .context("Media contains no tracks")?;
    let stream = |kind: &str| {
        streams
            .iter()
            .find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1)
            .unwrap_or(&Value::Null)
    };
    let video = stream("video");
    let audio = stream("audio");
    ensure!(
        !video.is_null() || !audio.is_null(),
        "No playable audio or video track. Convert this source and retry."
    );
    let number = |x: &Value| {
        x.as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| x.as_f64())
            .filter(|n| n.is_finite())
    };
    let codec = |x: &Value| x["codec_name"].as_str().map(str::to_owned);
    let rate = |v: &Value| -> Option<f64> {
        let (a, b) = v.as_str()?.split_once('/')?;
        let ratio = a.parse::<f64>().ok()? / b.parse::<f64>().ok()?;
        (ratio.is_finite() && ratio > 0.).then_some(ratio)
    };
    let still = kind(path) == Some(MediaKind::Image);
    let mut width = video["width"].as_u64().unwrap_or(0) as u32;
    let mut height = video["height"].as_u64().unwrap_or(0) as u32;
    let rotation = video["side_data_list"]
        .as_array()
        .and_then(|a| a.iter().find_map(|v| v["rotation"].as_i64()))
        .or_else(|| number(&video["tags"]["rotate"]).map(|v| v as i64))
        .unwrap_or(0);
    if rotation.rem_euclid(180) == 90 {
        std::mem::swap(&mut width, &mut height)
    }
    Ok(Probe {
        container: v["format"]["format_name"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        video_codec: codec(video),
        audio_codec: codec(audio),
        // Never extend a picture trim into the trailing AAC packet.
        duration: number(&video["duration"])
            .filter(|duration| *duration > 0.)
            .or_else(|| number(&v["format"]["duration"]))
            .or_else(|| number(&audio["duration"]))
            .unwrap_or_default(),
        container_duration: number(&v["format"]["duration"]),
        fps: if still {
            0.
        } else {
            rate(&video["avg_frame_rate"])
                .or_else(|| rate(&video["r_frame_rate"]))
                .unwrap_or_default()
        },
        width,
        height,
        rotation,
        channels: audio["channels"].as_u64().unwrap_or_default() as usize,
        rate: number(&audio["sample_rate"]).unwrap_or_default() as u32,
    })
}

pub(crate) fn ffmpeg(path: &Path) -> Command {
    let mut command = project::ffmpeg();
    command
        .args([
            "-nostdin",
            "-hide_banner",
            "-v",
            "error",
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ])
        .arg(path)
        .stderr(Stdio::null());
    command
}
pub(crate) struct Decode(Child);
impl Decode {
    pub fn with_timestamps(mut cmd: Command) -> Result<(Self, BufReader<ChildStderr>)> {
        cmd.stderr(Stdio::piped());
        let mut child = Self::start(cmd)?;
        let timestamps = child.0.stderr.take().context("Cannot read video timing.")?;
        Ok((child, BufReader::new(timestamps)))
    }

    pub fn start(mut cmd: Command) -> Result<Self> {
        Ok(Self(
            cmd.stdout(Stdio::piped())
                .spawn()
                .context("Install FFmpeg to decode local media.")?,
        ))
    }
    pub fn read_block(&mut self, block: &mut [u8]) -> Result<usize> {
        let mut count = 0;
        let pipe = self.0.stdout.as_mut().unwrap();
        while count < block.len() {
            let n = pipe.read(&mut block[count..])?;
            if n == 0 {
                ensure!(
                    self.0.wait()?.success(),
                    "Decoding stopped. Check the source for errors."
                );
                break;
            }
            count += n;
        }
        Ok(count)
    }
}
impl Drop for Decode {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) fn proxy(path: &Path, dest: &Path) -> Result<()> {
    let tmp = tempfile::Builder::new()
        .suffix(".mp4")
        .tempfile_in(dest.parent().unwrap())?;
    let done = ffmpeg(path)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-vf",
            "scale=1280:720:force_original_aspect_ratio=decrease:force_divisible_by=2,setsar=1",
            "-fps_mode",
            "passthrough",
            "-enc_time_base:v",
            "demux",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-preset",
            "ultrafast",
            "-g",
            "1",
            "-crf",
            "20",
            "-threads",
            "2",
            "-c:a",
            "aac",
            "-y",
        ])
        .arg(tmp.path())
        .status()?;
    ensure!(
        done.success(),
        "Proxy creation failed. Check free disk space and try again."
    );
    tmp.persist(dest)?;
    Ok(())
}
