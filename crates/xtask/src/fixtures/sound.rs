use super::SCRIPT;
use anyhow::{Result, ensure};
use flite_rs::Engine;
use hound::{SampleFormat, WavSpec, WavWriter};
use std::{f64::consts::TAU, fmt::Write, fs, path::Path};

fn stamp(seconds: f64) -> String {
    let ms = (seconds * 1000.).round() as u32;
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

pub fn voice(dir: &Path, base: &str, lines: &[usize], clipped: bool) -> Result<()> {
    let mut synth = Engine::new();
    ensure!(synth.select_voice("slt"), "Offline voice unavailable");
    let clock_model = flite_rs::clustergen::ClustergenVoice::parse(flite_rs::SLT_VOICE_DATA)
        .expect("embedded timing model");
    let rate = synth.sample_rate() as usize;
    let mut samples = vec![0_i16; rate * 3 * lines.len()];
    let mut srt = String::new();
    let mut n = 0;
    for (i, &line) in lines.iter().enumerate() {
        let text = SCRIPT[line];
        let spoken = synth.synthesize(text);
        let duration = spoken.samples.len() as f64 / rate as f64;
        ensure!(
            duration < 2.85,
            "Speech exceeded its shot ({text}, {duration:.3} s)"
        );
        let start = (rate * 3 * i) + (rate / 8);
        let peak = spoken
            .samples
            .iter()
            .map(|x| x.unsigned_abs())
            .max()
            .unwrap_or(1) as f32;
        for (j, x) in spoken.samples.iter().enumerate() {
            let overload = clipped && i == 0 && (rate / 3..rate * 4 / 3).contains(&j);
            let gain = if overload { 420_000. } else { 23_000. };
            samples[start + j] = (*x as f32 * gain / peak) as i16;
        }
        // Obtain phoneme boundaries from the synthesizer, then adjust the
        // linguistic clock to the actual number of samples emitted by the voice.
        let mut utt = synth.analyse(text);
        clock_model.trajectories(&mut utt, synth.params());
        let end = |s| utt.feature_f32(s, "end") as f64;
        let finish = end(utt.iter_relation("Segment").last().unwrap());
        let words: Vec<_> = utt.iter_relation("Word").collect();
        ensure!(
            words.len() == text.split_whitespace().count() && finish > 0.,
            "Unexpected normalization for {text}"
        );
        for (id, word) in words.into_iter().zip(text.split_whitespace()) {
            let node = utt.item_as(id, "SylStructure").unwrap();
            let first = utt.daughter(utt.daughter(node).unwrap()).unwrap();
            let last = utt.last_daughter(utt.last_daughter(node).unwrap()).unwrap();
            let from = utt
                .prev(utt.item_as(first, "Segment").unwrap())
                .map(end)
                .unwrap_or_default();
            let to = end(last);
            let clock = |t: f64| stamp(start as f64 / rate as f64 + t * duration / finish);
            ensure!(to > from, "Missing voice timings");
            n += 1;
            writeln!(srt, "{n}\n{} --> {}\n{word}\n", clock(from), clock(to))?;
        }
    }
    fs::write(dir.join(format!("{base}.srt")), srt)?;
    let mut writer = wav(&dir.join(format!("{base}.wav")), rate as u32)?;
    for sample in samples {
        writer.write_sample(sample)?;
    }
    writer.finalize()?;
    Ok(())
}

fn wav(path: &Path, rate: u32) -> Result<WavWriter<std::io::BufWriter<fs::File>>> {
    Ok(WavWriter::create(
        path,
        WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        },
    )?)
}
pub fn music(path: &Path) -> Result<()> {
    let rate = 48_000;
    let mut track = wav(path, rate)?;
    let roots = [146.832, 110., 130.813, 98.];
    for frame in 0..24 * rate {
        let t = frame as f64 / rate as f64 - 0.25;
        if t < 0. {
            track.write_sample(0_i16)?;
            continue;
        }
        let beat = (t * 2.).floor() as usize;
        let dt = t % 0.5;
        let note = roots[(beat / 4) % roots.len()];
        let bass = (TAU * (55. * dt + 2.1 * (1. - (-35. * dt).exp()))).sin() * (-16. * dt).exp();
        let tick = (TAU * 2200. * dt).sin() * (-102. * dt).exp();
        let pad = [1., 1.5, 2., 2.5]
            .into_iter()
            .map(|ratio| (TAU * note * ratio * dt).sin())
            .sum::<f64>()
            * 0.046;
        let pluck = (TAU * note * [4., 3., 5., 6.][beat % 4] * dt).sin() * 0.09;
        let envelope = (1. - (-90. * dt).exp()) * (-4.5 * dt).exp() * (1. - (dt / 0.5).powi(8));
        let sample = 0.56 * bass + 0.17 * tick + (pad + pluck) * envelope;
        track.write_sample((sample * 32767.) as i16)?;
    }
    track.finalize()?;
    Ok(())
}
