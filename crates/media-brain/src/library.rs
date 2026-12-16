use crate::{
    MediaKind, Probe, Transcriber, Word, analyze_audio, analyze_visual,
    audio::Audio,
    kind, probe,
    visual::{Keyframe, Visual},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Bin {
    TalkingHead,
    BRoll,
    ScreenRecording,
    Music,
    Graphic,
    Photo,
}
impl Bin {
    pub fn label(&self) -> &'static str {
        match self {
            Self::TalkingHead => "Talking head",
            Self::BRoll => "B-roll",
            Self::ScreenRecording => "Screen recordings",
            Self::Music => "Music",
            Self::Graphic => "Logos and graphics",
            Self::Photo => "Photos",
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Media {
    pub id: String,
    pub path: PathBuf,
    pub sha256: String,
    pub bin: Bin,
    pub probe: Probe,
    pub proxy: Option<PathBuf>,
    pub visual: Visual,
    pub audio: Audio,
    pub flags: BTreeSet<String>,
    pub words: Vec<Word>,
    pub frames: Vec<Keyframe>,
    pub description: String,
}
impl Media {
    pub fn name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
    }
    pub fn transcript(&self) -> String {
        self.words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
    pub fn shots(&self) -> Vec<crate::Span> {
        self.visual.shots(&self.probe)
    }
    pub fn source(&self, preview: bool) -> &Path {
        if preview
            && let Some(path) = &self.proxy
            && path.is_file()
        {
            return path;
        }
        &self.path
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Match {
    pub media_id: String,
    pub start: f64,
    pub end: f64,
    pub confidence: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Line {
    pub number: usize,
    pub text: String,
    pub matches: Vec<Match>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Library {
    pub media: Vec<Media>,
    pub lines: Vec<Line>,
}
impl Library {
    pub fn by_id(&self, id: &str) -> Option<&Media> {
        self.media.iter().find(|m| m.id == id)
    }
    pub fn missing(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|line| line.matches.is_empty())
    }
    pub fn set_script(&mut self, script: &str) {
        self.lines = script
            .lines()
            .map(|s| s.trim().trim_start_matches(['#', '-', '*', ' ']))
            .filter(|s| !s.is_empty())
            .enumerate()
            .map(|(i, text)| {
                let query: Vec<_> = text
                    .split_whitespace()
                    .map(token)
                    .filter(|s| !s.is_empty())
                    .collect();
                let mut matches = Vec::new();
                for media in &self.media {
                    if query.is_empty() || media.words.is_empty() {
                        continue;
                    }
                    let tokens = media
                        .words
                        .iter()
                        .map(|w| token(&w.text))
                        .collect::<Vec<_>>();
                    let mut best: Option<Match> = None;
                    for (start, window) in tokens.windows(query.len()).enumerate() {
                        let count = window.iter().zip(&query).filter(|(a, b)| a == b).count();
                        let confidence = count as f64 / query.len() as f64;
                        if confidence >= 0.75
                            && best.as_ref().is_none_or(|m| m.confidence < confidence)
                        {
                            best = Some(Match {
                                media_id: media.id.clone(),
                                start: media.words[start].start,
                                end: media.words[start + query.len() - 1].end,
                                confidence,
                            });
                        }
                    }
                    if let Some(found) = best {
                        matches.push(found);
                    }
                }
                matches.sort_by(|a, b| {
                    b.confidence.total_cmp(&a.confidence).then_with(|| {
                        let quality = |m: &Match| {
                            self.by_id(&m.media_id)
                                .map(|m| m.flags.len())
                                .unwrap_or(usize::MAX)
                        };
                        quality(a).cmp(&quality(b))
                    })
                });
                Line {
                    number: i + 1,
                    text: text.to_string(),
                    matches,
                }
            })
            .collect();
    }
    pub(crate) fn flag_duplicates(&mut self) {
        // Preserve the best take. An exact match wins even if it has no audio.
        let mut order = (0..self.media.len()).collect::<Vec<_>>();
        order.sort_by_key(|&i| self.media[i].flags.len());
        for (i, &index) in order.iter().enumerate() {
            for &prior in &order[..i] {
                let (a, b) = (&self.media[prior], &self.media[index]);
                if a.sha256 == b.sha256 {
                    self.media[index].flags.insert("duplicate".into());
                    break;
                }
                if a.bin != b.bin || a.visual.frames == 0 || b.visual.frames == 0 {
                    continue;
                }
                let ratio = (a.probe.duration - b.probe.duration).abs() / a.probe.duration.max(1.);
                let distance = (a.visual.hash ^ b.visual.hash).count_ones();
                let color = a
                    .visual
                    .color
                    .iter()
                    .zip(b.visual.color)
                    .map(|(x, y)| (x - y).abs())
                    .sum::<f64>();
                let words = |m: &Media| {
                    m.words
                        .iter()
                        .map(|w| token(&w.text))
                        .collect::<BTreeSet<_>>()
                };
                let (aw, bw) = (words(a), words(b));
                let similar = if aw.is_empty() && bw.is_empty() {
                    color < 0.045 && distance <= 2
                } else {
                    aw.intersection(&bw).count() as f64 / aw.union(&bw).count() as f64 >= 0.8
                };
                if ratio <= 0.12 && distance <= 10 && color < 0.22 && similar {
                    self.media[index].flags.insert("near_duplicate".into());
                    break;
                }
            }
        }
    }
}
/// Vowel signs and viramas are meaningful parts of words. Dropping them
/// breaks both script coverage and FTS queries for Indic languages.
pub fn word_character(c: char) -> bool {
    use unicode_general_category::{GeneralCategory::*, get_general_category};
    c.is_alphanumeric()
        || matches!(
            get_general_category(c),
            NonspacingMark | SpacingMark | EnclosingMark
        )
}
pub(crate) fn token(s: &str) -> String {
    s.chars()
        .filter(|&c| word_character(c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn classify(kind: MediaKind, v: &Visual, w: &[Word], probe: &Probe) -> Bin {
    match kind {
        MediaKind::Image
            if probe.video_codec.as_deref() == Some("png")
                && (probe.width == probe.height || probe.width <= 512) =>
        {
            Bin::Graphic
        }
        MediaKind::Image => Bin::Photo,
        MediaKind::Audio if w.is_empty() => Bin::Music,
        MediaKind::Audio => Bin::TalkingHead,
        MediaKind::Video if !w.is_empty() && v.skin_fraction > 0.02 => Bin::TalkingHead,
        MediaKind::Video
            if v.static_fraction > 0.93
                && v.edge_density > 0.09
                && v.text_fraction > 0.4
                && ((v.skin_fraction < 0.02 && v.panel_edges >= 1.) || !v.clicks.is_empty()) =>
        {
            Bin::ScreenRecording
        }
        MediaKind::Video => Bin::BRoll,
    }
}
pub fn hash(path: &Path) -> Result<String> {
    let mut reader = fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    Ok(hex::encode(digest.finalize()))
}
pub(crate) fn sidecar(path: &Path) -> Option<PathBuf> {
    ["srt", "SRT", "vtt", "VTT"]
        .into_iter()
        .map(|ext| path.with_extension(ext))
        .find(|p| p.is_file() && super::can_import(p))
}
pub(crate) fn analyze(
    path: &Path,
    root: &Path,
    id: &str,
    sha: String,
    model: Option<&Transcriber>,
) -> Result<Media> {
    let kind = kind(path).unwrap();
    let probe = probe(path)?;
    let proxy = if probe.needs_proxy() {
        // Older proxies may have duplicated frames to force a constant cadence.
        let dest = root.join("proxies").join(format!("{sha}-pts.mp4"));
        if !dest.is_file() {
            crate::probe::proxy(path, &dest)?
        }
        Some(dest)
    } else {
        None
    };
    let source = proxy.as_deref().unwrap_or(path);
    let visual = if probe.video_codec.is_some() {
        analyze_visual(source, &probe)?
    } else {
        Visual::default()
    };
    let frames = if visual.frames > 0 {
        crate::visual::keyframes(
            source,
            &root.join("index/frames").join(format!("{sha}-pts")),
            &visual,
            &probe,
        )?
    } else {
        vec![]
    };
    let audio = if probe.channels > 0 {
        analyze_audio(path, probe.channels)?
    } else {
        Audio::default()
    };
    let words = if let Some(side) = sidecar(path) {
        crate::read_srt(&side)?
    } else if let Some(model) = model
        && probe.channels > 0
        && audio.energy > 0.003
        && !audio.music_like
    {
        model.transcribe(path).context(crate::SpeechUnavailable)?
    } else {
        vec![]
    };
    ensure!(
        words.iter().all(|w| w.end.is_finite() && w.end >= w.start),
        "Invalid transcript. Check the subtitle timestamps."
    );
    let bin = classify(kind, &visual, &words, &probe);
    let mut flags = BTreeSet::new();
    if visual.shake > 1.8 {
        flags.insert("shaky".into());
    }
    if visual.frames > 0 && visual.sharpness < 65. {
        flags.insert("out_of_focus".into());
    }
    if !audio.clipping.is_empty() {
        flags.insert("clipped_audio".into());
    }
    if probe.channels > 0
        && (audio.energy < 0.003 || audio.silence.iter().any(|s| s.end - s.start > 4.))
    {
        flags.insert("silent".into());
    }
    let description = format!(
        "{} · {} · {} shots",
        bin.label(),
        if visual.warmth > 0.08 {
            "warm"
        } else if visual.warmth < -0.08 {
            "cool"
        } else {
            "neutral"
        },
        visual.cuts.len() + 1
    );
    Ok(Media {
        id: id.into(),
        path: path.into(),
        sha256: sha,
        bin,
        probe,
        proxy,
        visual,
        audio,
        flags,
        words,
        frames,
        description,
    })
}
