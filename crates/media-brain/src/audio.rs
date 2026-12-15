use crate::probe::{Decode, ffmpeg};
use anyhow::{Result, ensure};
use ebur128::{EbuR128, Mode};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Audio {
    pub lufs: Option<f64>,
    pub peak: f64,
    pub silence: Vec<Span>,
    pub clipping: Vec<Span>,
    pub beats: Vec<f64>,
    pub energy: f64,
    pub onsets_per_min: f64,
    pub dynamic_db: f64,
    pub music_like: bool,
}
const RATE: usize = 48000;
const BLOCK: usize = RATE / 100;
fn spans(flags: &[bool], min: usize, bridge: usize) -> Vec<Span> {
    let mut ranges = Vec::<(usize, usize)>::new();
    for (i, flag) in flags.iter().enumerate().filter(|(_, b)| **b) {
        debug_assert!(*flag);
        if let Some(last) = ranges.last_mut()
            && i <= last.1 + bridge
        {
            last.1 = i + 1;
        } else {
            ranges.push((i, i + 1));
        }
    }
    ranges
        .into_iter()
        .filter(|(a, b)| b - a >= min)
        .map(|(a, b)| Span {
            start: a as f64 / 100.,
            end: b as f64 / 100.,
        })
        .collect()
}
fn onsets(rms: &[f64]) -> Vec<f64> {
    let mut candidates = Vec::new();
    let mut mean = 0.;
    for (i, &level) in rms.iter().enumerate() {
        let rise = level - mean;
        if level > 0.008 && rise > 0.012 && level > mean * 1.8 {
            candidates.push((i, rise));
        }
        mean = 0.75 * mean + 0.25 * level;
    }
    let max = candidates.iter().map(|(_, v)| *v).fold(0., f64::max);
    let mut picked = vec![];
    let mut idx = 0;
    while idx < candidates.len() {
        let start = candidates[idx].0;
        let mut best = candidates[idx];
        while idx < candidates.len() && candidates[idx].0 < start + 15 {
            if candidates[idx].1 > best.1 {
                best = candidates[idx]
            }
            idx += 1;
        }
        if best.1 > max * 0.19 {
            picked.push(best.0 as f64 / 100.)
        }
    }
    picked
}
/// Decode in fixed blocks. Do not downmix stereo before the BS.1770 measurement.
pub fn analyze_audio(path: &Path, channels: usize) -> Result<Audio> {
    let channels = channels.clamp(1, 2);
    let mut cmd = ffmpeg(path);
    cmd.args([
        "-map",
        "0:a:0",
        "-vn",
        "-ar",
        "48000",
        "-ac",
        &channels.to_string(),
        "-f",
        "f32le",
        "pipe:1",
    ]);
    let mut source = Decode::start(cmd)?;
    let mut meter = EbuR128::new(channels as u32, RATE as u32, Mode::I)?;
    let mut block = vec![0u8; BLOCK * channels * 4];
    let mut samples = vec![0f32; BLOCK * channels];
    let mut rms = Vec::new();
    let mut clipped = vec![];
    let mut max = 0.0f32;
    loop {
        let bytes = source.read_block(&mut block)?;
        if bytes == 0 {
            break;
        }
        ensure!(
            bytes % (4 * channels) == 0,
            "The audio stream is truncated. Convert the file and try again."
        );
        let mut square = 0.;
        let mut hot = 0;
        let count = bytes / 4;
        for (sample, bytes) in samples
            .iter_mut()
            .zip(block[..bytes].as_chunks::<4>().0.iter())
        {
            let x = f32::from_le_bytes(*bytes);
            ensure!(
                x.is_finite(),
                "Invalid audio sample. Convert this recording before import."
            );
            *sample = x;
            square += f64::from(x * x);
            max = max.max(x.abs());
            if x.abs() >= 0.985 {
                hot += 1;
            }
        }
        meter.add_frames_f32(&samples[..count])?;
        rms.push((square / count as f64).sqrt());
        clipped.push(hot >= count / 40 + 2);
        if bytes < block.len() {
            break;
        }
    }
    let lufs = meter.loudness_global()?;
    let silence = spans(&rms.iter().map(|&v| v < 0.003).collect::<Vec<_>>(), 25, 2);
    let clipping = spans(&clipped, 2, 3);
    let beats = onsets(&rms);
    let duration = rms.len() as f64 / 100.;
    let mut changes: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    changes.sort_by(f64::total_cmp);
    let median = changes.get(changes.len() / 2).copied().unwrap_or_default();
    let regular = changes
        .iter()
        .filter(|&&v| (v - median).abs() < 0.045)
        .count();
    let music_like = changes.len() >= 4 && regular * 4 >= changes.len() * 3;
    let energy = (rms.iter().map(|x| x * x).sum::<f64>() / rms.len().max(1) as f64).sqrt();
    rms.sort_by(f64::total_cmp);
    let quantile = |q: f64| {
        rms.get((rms.len() as f64 * q) as usize)
            .copied()
            .unwrap_or(0.)
            .max(0.002)
    };
    Ok(Audio {
        lufs: lufs.is_finite().then_some(lufs),
        peak: max.into(),
        silence,
        clipping,
        onsets_per_min: beats.len() as f64 * 60. / duration.max(0.01),
        beats,
        energy,
        dynamic_db: 20. * (quantile(0.9) / quantile(0.2)).log10(),
        music_like,
    })
}

#[test]
fn silence_merges_only_short_gaps() {
    assert_eq!(
        spans(&[true, true, false, true, true, false, false, true], 3, 1),
        [Span {
            start: 0.,
            end: 0.05
        }]
    );
}
