use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

/// Only these modes are accepted from a project file. Raw model paths are
/// available exclusively to the user who starts the daemon from the CLI.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Speech {
    #[default]
    English,
    Multilingual,
    Hindi,
    Sidecars,
}
impl Speech {
    pub fn model(self) -> &'static str {
        match self {
            Self::English => "base.en",
            Self::Multilingual => "base",
            Self::Hindi => "small-q5_1",
            Self::Sidecars => "sidecars",
        }
    }
    pub fn language(self) -> Option<&'static str> {
        match self {
            Self::Hindi => Some("hi"),
            _ => None,
        }
    }
    pub fn options(self) -> crate::Options {
        crate::Options {
            model: self.model().to_owned(),
            language: self.language().map(str::to_owned),
            ..Default::default()
        }
    }
    pub fn load(project: &project::Project) -> Result<Self> {
        let path = project.scoped(Path::new("speech.json"))?;
        match fs::read(path) {
            Ok(raw) => Ok(serde_json::from_slice(&raw)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save(self, project: &project::Project) -> Result<()> {
        project::save_json(&project.scoped(Path::new("speech.json"))?, &self)
    }
}

#[test]
fn projects_keep_the_selected_speech_mode_and_reject_external_models() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let project = project::Project::create(dir.path(), Default::default())?;
    assert_eq!(Speech::load(&project)?, Speech::English);
    for choice in [Speech::Sidecars, Speech::Hindi, Speech::Multilingual] {
        choice.save(&project)?;
        assert_eq!(Speech::load(&project::Project::open(dir.path())?)?, choice);
    }
    fs::write(dir.path().join("speech.json"), r#""/tmp/untrusted.bin""#)?;
    assert!(Speech::load(&project).is_err());
    Ok(())
}

/// A distinct error category keeps model failures actionable across the daemon boundary.
#[derive(Debug)]
pub struct SpeechUnavailable;
impl std::fmt::Display for SpeechUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "Local speech recognition could not finish. Check the model or supply subtitles.",
        )
    }
}
impl std::error::Error for SpeechUnavailable {}
impl SpeechUnavailable {
    pub const EXIT_CODE: i32 = 3;
}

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
            "small-q5_1" => "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
            path if Path::new(path).is_file() => return Ok(PathBuf::from(path)),
            _ => bail!(
                "Choose base.en, base, small-q5_1, small.en, tiny.en or an installed Whisper model."
            ),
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
        language: Option<String>,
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
                language: name.ends_with(".en").then(|| "en".to_owned()),
                ctx: Mutex::new(None),
            }
        }
        pub fn with_language(mut self, language: Option<&str>) -> Result<Self> {
            if let Some(lang) = language {
                ensure!(
                    (2..=3).contains(&lang.len())
                        && lang.bytes().all(|c| c.is_ascii_lowercase())
                        && whisper_rs::get_lang_id(lang).is_some(),
                    "Choose a supported speech language code, such as hi or en."
                );
                ensure!(
                    !self.model.ends_with(".en") || lang == "en",
                    "Use a multilingual model for this language."
                );
                self.language = Some(lang.to_owned());
            }
            Ok(self)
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
                    params.set_language(self.language.as_deref());
                    // Hindi and Urdu share much of their spoken vocabulary.
                    // Provide a Devanagari context when Hindi was selected.
                    if self.language.as_deref() == Some("hi") {
                        params.set_initial_prompt("यह हिन्दी भाषा में लिखा गया है।");
                    }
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
    pub fn with_language(self, _language: Option<&str>) -> Result<Self> {
        Ok(self)
    }
    pub fn transcribe(&self, _path: &Path) -> Result<Vec<Word>> {
        anyhow::bail!(
            "Speech recognition is unavailable in this build. Add an SRT beside the clip or enable Whisper."
        )
    }
}

#[cfg(all(test, feature = "whisper"))]
#[test]
fn language_selection_is_local_and_validated_before_inference() {
    let speech = Speech::Hindi;
    assert!(
        Transcriber::new(speech.model())
            .with_language(speech.language())
            .is_ok()
    );
    for invalid in ["", "hi\0", "hindi", "HI", "हिं"] {
        assert!(
            Transcriber::new("base")
                .with_language(Some(invalid))
                .is_err()
        );
    }
    assert!(
        Transcriber::new("base.en")
            .with_language(Some("hi"))
            .is_err()
    );
    assert!(serde_json::from_str::<Speech>(r#""/tmp/untrusted.bin""#).is_err());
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
