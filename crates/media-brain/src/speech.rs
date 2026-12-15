use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Word {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

fn timestamp(s: &str) -> Result<f64> {
    let parts: Vec<_> = s.split(':').collect();
    ensure!((2..=3).contains(&parts.len()), "Use SRT or WebVTT timing.");
    let mut seconds = 0.;
    for field in parts {
        seconds = seconds * 60. + field.replace(',', ".").parse::<f64>()?;
    }
    ensure!(seconds.is_finite() && seconds >= 0., "Invalid caption time");
    Ok(seconds)
}
fn split_words(text: &str, start: f64, end: f64) -> Vec<Word> {
    let parts = text.split_whitespace().collect::<Vec<_>>();
    let dt = (end - start) / parts.len().max(1) as f64;
    parts
        .into_iter()
        .enumerate()
        .map(|(i, w)| Word {
            start: start + i as f64 * dt,
            end: start + (i + 1) as f64 * dt,
            text: w.into(),
        })
        .collect()
}
pub fn read_srt(path: &Path) -> Result<Vec<Word>> {
    let raw = fs::read_to_string(path)?.replace("\r\n", "\n");
    let mut words = vec![];
    for cue in raw.trim_start_matches('\u{feff}').split("\n\n") {
        let mut lines = cue.lines();
        let Some((start, end)) = lines.find_map(|line| line.split_once("-->")) else {
            continue;
        };
        let start = timestamp(start.trim())?;
        let end = timestamp(end.split_whitespace().next().context("Missing end time")?)?;
        ensure!(
            end > start,
            "Fix the reversed caption before importing the script."
        );
        words.extend(split_words(
            &lines.collect::<Vec<_>>().join(" "),
            start,
            end,
        ));
    }
    ensure!(
        !words.is_empty(),
        "Caption file is empty. Check its timestamps and retry."
    );
    words.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(words)
}

#[cfg(feature = "whisper")]
mod local {
    use super::*;
    use crate::probe::{Decode, ffmpeg};
    use anyhow::bail;
    use sha2::{Digest, Sha256};
    use std::{io::Read, path::PathBuf, sync::Mutex};
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    fn model_dir() -> Result<PathBuf> {
        let dirs = directories::ProjectDirs::from("studio", "", &project::BRAND.name)
            .context("Select a local model directory.")?;
        Ok(dirs.data_local_dir().join("models"))
    }
    fn local_model(model: &str) -> Result<PathBuf> {
        let hash = match model {
            "base.en" => "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
            "tiny.en" => "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f",
            "small.en" => "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d",
            "base" => "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
            path if Path::new(path).is_file() => return Ok(PathBuf::from(path)),
            _ => bail!("Choose base.en, base, small.en, tiny.en or an installed Whisper model."),
        };
        let dir = model_dir()?;
        fs::create_dir_all(&dir)?;
        let target = dir.join(format!("ggml-{model}.bin"));
        let valid = |p: &Path| -> Result<bool> {
            let mut hasher = Sha256::new();
            std::io::copy(&mut fs::File::open(p)?, &mut hasher)?;
            Ok(hex::encode(hasher.finalize()) == hash)
        };
        if target.is_file() && valid(&target)? {
            return Ok(target);
        }
        // This request contains a static model identifier only. Never send media or prompts.
        let url = format!(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-{model}.bin"
        );
        let mut response = ureq::get(url).call().map_err(|_| {
            anyhow::anyhow!(
                "The speech model could not be downloaded. Connect once or select a local model."
            )
        })?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        std::io::copy(
            &mut response.body_mut().as_reader().take(500_000_000),
            &mut tmp,
        )?;
        ensure!(
            valid(tmp.path())?,
            "The model download is incomplete. Retry on a stable connection."
        );
        tmp.persist(&target)?;
        Ok(target)
    }
    pub struct Transcriber {
        model: String,
        ctx: Mutex<Option<WhisperContext>>,
    }
    impl Default for Transcriber {
        fn default() -> Self {
            Self::new("base.en")
        }
    }
    impl Transcriber {
        pub fn new(name: &str) -> Self {
            Self {
                model: name.into(),
                ctx: Mutex::new(None),
            }
        }
        pub fn transcribe(&self, path: &Path) -> Result<Vec<Word>> {
            whisper_rs::install_logging_hooks();
            // Serialize inference to bound model memory. Other worker threads decode and analyze concurrently.
            let mut ctx = self
                .ctx
                .lock()
                .map_err(|_| anyhow::anyhow!("Restart the speech engine and retry."))?;
            if ctx.is_none() {
                let local = local_model(&self.model)?;
                let mut p = WhisperContextParameters::default();
                p.use_gpu(cfg!(any(target_os = "macos", feature = "cuda")));
                *ctx = Some(WhisperContext::new_with_params(&local, p).or_else(|_| {
                    let mut cpu = WhisperContextParameters::default();
                    cpu.use_gpu(false);
                    WhisperContext::new_with_params(&local, cpu)
                })?);
            }
            let mut state = ctx.as_ref().unwrap().create_state()?;
            let mut cmd = ffmpeg(path);
            cmd.args(["-vn", "-ar", "16000", "-ac", "1", "-f", "f32le", "pipe:1"]);
            let mut source = Decode::start(cmd)?;
            let mut raw = vec![0; 16_000 * 4 * 30];
            let mut words = vec![];
            let mut offset = 0.;
            loop {
                let n = source.read_block(&mut raw)?;
                if n == 0 {
                    break;
                }
                let samples = raw[..n]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect::<Vec<_>>();
                let duration = samples.len() as f64 / 16000.;
                if duration > 0.1 && samples.iter().any(|x| x.abs() > 0.015) {
                    let mut params = FullParams::new(SamplingStrategy::BeamSearch {
                        beam_size: 4,
                        patience: -1.,
                    });
                    params.set_language(if self.model.ends_with(".en") {
                        Some("en")
                    } else {
                        None
                    });
                    params.set_n_threads(4);
                    params.set_print_special(false);
                    params.set_print_progress(false);
                    params.set_print_realtime(false);
                    params.set_print_timestamps(false);
                    params.set_token_timestamps(true);
                    params.set_split_on_word(true);
                    params.set_max_len(1);
                    params.set_no_context(true);
                    state.full(params, &samples)?;
                    for seg in state.as_iter() {
                        let text = seg.to_str_lossy()?;
                        let start = (seg.start_timestamp() as f64 / 100.).clamp(0., duration);
                        let end = (seg.end_timestamp() as f64 / 100.).clamp(start, duration);
                        if end > start {
                            words.extend(split_words(&text, offset + start, offset + end));
                        }
                    }
                }
                offset += duration;
                if n < raw.len() {
                    break;
                }
            }
            Ok(words)
        }
    }
}
#[cfg(feature = "whisper")]
pub use local::Transcriber;

#[cfg(not(feature = "whisper"))]
#[derive(Default)]
pub struct Transcriber;
#[cfg(not(feature = "whisper"))]
impl Transcriber {
    pub fn new(_model: &str) -> Self {
        Self
    }
    pub fn transcribe(&self, _path: &Path) -> Result<Vec<Word>> {
        anyhow::bail!(
            "Speech recognition is unavailable in this build. Add an SRT beside the clip or enable Whisper."
        )
    }
}

#[test]
fn srt_handles_crlf_and_multiline_cues() -> Result<()> {
    let file = tempfile::NamedTempFile::new()?;
    fs::write(
        file.path(),
        "1\r\n00:00:01,000 --> 00:00:02,000\r\nnew\r\nday\r\n",
    )?;
    let words = read_srt(file.path())?;
    assert_eq!(
        words[1],
        Word {
            text: "day".into(),
            start: 1.5,
            end: 2.
        }
    );
    Ok(())
}
