use anyhow::{Context, Result, ensure};
use media_brain::{Bin, Library, Media};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

macro_rules! options {
    ($ty:ident, $($(#[$attr:meta])* $variant:ident),+) => {
        #[derive(Debug,Clone,Copy,PartialEq,Eq,Hash,Serialize,Deserialize,JsonSchema)]
        #[serde(rename_all="snake_case")]
        pub enum $ty {$($(#[$attr])* $variant),+}
    };
}
options!(
    Strategy,
    HookFirstFast,
    StoryArc,
    ProblemSolutionDemo,
    #[serde(rename = "teaser_15s")]
    Teaser15s,
    StyleMatch,
    Custom
);
options!(
    Role, Hook, Setup, Problem, Solution, Demo, Proof, Cta, Outro, Other
);
options!(Track, ARoll, BRoll, Overlay, Music, Sfx, Voice);
options!(Reframe, None, Center, TrackSubject, FollowCursor);
options!(Transition, Cut, Dissolve, Whip, Zoom, None);
options!(
    GraphicKind,
    Title,
    LowerThird,
    Callout,
    KineticText,
    LogoSting,
    MissingShotCard
);
options!(SoundKind, Click, Chime, Whoosh);
options!(
    GapReason,
    MissingFootage,
    ShortVersion,
    UserSkipped,
    InsufficientTime
);

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
pub enum Aspect {
    #[default]
    #[serde(rename = "16:9")]
    Wide,
    #[serde(rename = "9:16")]
    Portrait,
    #[serde(rename = "1:1")]
    Square,
    #[serde(rename = "4:5")]
    Feed,
}
impl Aspect {
    pub fn dimensions(self, preview: bool) -> (u32, u32) {
        match (self, preview) {
            (Self::Wide, false) => (1920, 1080),
            (Self::Portrait, false) => (1080, 1920),
            (Self::Square, false) => (1080, 1080),
            (Self::Feed, false) => (1080, 1350),
            (Self::Wide, true) => (640, 360),
            (Self::Portrait, true) => (360, 640),
            (Self::Square, true) => (360, 360),
            (Self::Feed, true) => (360, 450),
        }
    }
    pub fn slug(self) -> &'static str {
        match self {
            Self::Wide => "16x9",
            Self::Portrait => "9x16",
            Self::Square => "1x1",
            Self::Feed => "4x5",
        }
    }
}
pub const ALL: [Strategy; 5] = [
    Strategy::HookFirstFast,
    Strategy::StoryArc,
    Strategy::ProblemSolutionDemo,
    Strategy::Teaser15s,
    Strategy::StyleMatch,
];

impl Strategy {
    pub fn title(self) -> &'static str {
        match self {
            Self::HookFirstFast => "Lead with the payoff",
            Self::StoryArc => "Tell the story",
            Self::ProblemSolutionDemo => "Show the fix",
            Self::Teaser15s => "The 15-second teaser",
            Self::StyleMatch => "Follow the reference rhythm",
            Self::Custom => "Custom cut",
        }
    }
    pub fn target_seconds(self) -> f64 {
        match self {
            Self::HookFirstFast => 15.,
            Self::StoryArc => 18.,
            Self::ProblemSolutionDemo => 21.,
            Self::Teaser15s => 15.,
            Self::StyleMatch => 15.,
            Self::Custom => 18.,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub aspect: Aspect,
    #[schemars(range(min = 0.1, max = 14400))]
    pub duration_s: f64,
    #[schemars(range(min = 1, max = 120))]
    pub fps: f64,
    #[schemars(range(min= -36,max= -5))]
    pub loudness_lufs: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_card: Option<String>,
    #[schemars(range(min = 0, max = 1))]
    pub style_strength: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub median_shot_s: Option<f64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub media_id: String,
    pub in_s: f64,
    pub out_s: f64,
    pub offset_s: f64,
    pub track: Track,
    pub speed: f64,
    pub reframe: Reframe,
    pub punch_in: f64,
    pub transition_in: Transition,
    pub gain_db: f64,
}
impl Clip {
    pub fn duration(&self) -> f64 {
        // Different source offsets can give the same trim a different binary
        // rounding error. Keep time independent of where the shot was found.
        let span = (self.out_s - self.in_s) / self.speed;
        (span * 1_000_000_000.).round() / 1_000_000_000.
    }
    pub fn end(&self) -> f64 {
        self.offset_s + self.duration()
    }
    pub fn picture(&self) -> bool {
        matches!(self.track, Track::ARoll | Track::BRoll)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Caption {
    pub at_s: f64,
    pub end_s: f64,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Graphic {
    pub kind: GraphicKind,
    pub text: String,
    pub at_s: f64,
    pub duration_s: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sfx {
    pub kind: SoundKind,
    pub at_s: f64,
    pub gain_db: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Beat {
    pub role: Role,
    pub script_line: Option<usize>,
    pub duration_s: f64,
    #[schemars(length(min = 1))]
    pub clips: Vec<Clip>,
    pub captions: bool,
    pub cues: Vec<Caption>,
    pub motion_graphics: Vec<Graphic>,
    pub sfx: Vec<Sfx>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Music {
    pub media_id: String,
    pub in_s: f64,
    pub gain_db: f64,
    pub beat_sync: bool,
    pub duck_db: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Gap {
    pub line: usize,
    pub reason: GapReason,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EditPlan {
    #[schemars(regex(pattern = "^v([1-9]|10)$"))]
    pub id: String,
    pub strategy: Strategy,
    #[schemars(length(min = 1, max = 200))]
    pub rationale: String,
    pub target: Target,
    #[schemars(length(min = 1))]
    pub beats: Vec<Beat>,
    pub flagged_lines: Vec<Gap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub music: Option<Music>,
    #[schemars(length(max = 3))]
    pub thumbnail_frames_s: Vec<f64>,
}

pub fn playable(m: &Media) -> bool {
    m.probe.video_codec.is_some() && m.bin != Bin::Graphic && editable(m)
}
pub fn editable(m: &Media) -> bool {
    !m.path.components().any(|p| {
        matches!(
            p.as_os_str()
                .to_string_lossy()
                .to_ascii_lowercase()
                .as_str(),
            "style-ref" | "style-refs" | "style-references"
        )
    })
}
impl EditPlan {
    pub fn schema() -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(Self)).unwrap()
    }
    pub fn timeline(&self) -> impl Iterator<Item = (f64, &Beat)> {
        self.beats.iter().scan(0., |time, beat| {
            let at = *time;
            *time += beat.duration_s;
            Some((at, beat))
        })
    }
    pub fn duration(&self) -> f64 {
        self.beats.iter().map(|b| b.duration_s).sum()
    }
    pub fn cues(&self) -> Vec<Caption> {
        self.timeline()
            .filter(|(_, b)| b.captions)
            .flat_map(|(at, b)| {
                b.cues.iter().map(move |c| Caption {
                    at_s: c.at_s + at,
                    end_s: c.end_s + at,
                    text: c.text.clone(),
                })
            })
            .collect()
    }
    pub fn beat_at(&self, seconds: f64) -> Option<usize> {
        self.timeline()
            .position(|(at, b)| seconds >= at && seconds < at + b.duration_s)
    }
    pub fn validate(&self, library: &Library) -> Result<()> {
        let t = &self.target;
        ensure!(
            (1..=10).any(|n| self.id == format!("v{n}")),
            "Choose a version from v1 through v10."
        );
        ensure!(
            !self.rationale.trim().is_empty()
                && !self.rationale.contains(['\n', '\r'])
                && self.rationale.chars().count() <= 200,
            "Give the version a short, one-line explanation."
        );
        ensure!(
            (1.0..=120.).contains(&t.fps)
                && (0.1..=14400.).contains(&t.duration_s)
                && (-36.0..=-5.).contains(&t.loudness_lufs)
                && (0.0..=1.).contains(&t.style_strength)
                && t.median_shot_s.is_none_or(|v| v.is_finite() && v > 0.),
            "Check the delivery settings."
        );
        ensure!(
            !self.beats.is_empty() && (self.duration() - t.duration_s).abs() < 0.5 / t.fps,
            "The beats must fill the target duration."
        );
        ensure!(
            self.thumbnail_frames_s.len() <= 3
                && self
                    .thumbnail_frames_s
                    .iter()
                    .all(|&n| (0.0..t.duration_s).contains(&n)),
            "Choose thumbnail frames inside the movie."
        );
        let missing: HashSet<_> = library.missing().map(|l| l.number).collect();
        let mut covered = HashSet::new();
        let within =
            |at: f64, end: f64, duration: f64| at >= 0. && end > at && end <= duration + 1e-5;
        for b in &self.beats {
            ensure!(
                b.duration_s >= 1. / t.fps,
                "A beat needs at least one frame."
            );
            if let Some(n) = b.script_line {
                ensure!(
                    library.lines.iter().any(|l| l.number == n),
                    "Use a script line from this project."
                );
                covered.insert(n);
            }
            let mut picture_end = 0.;
            let mut timing = b.clips.iter().filter(|c| c.picture()).collect::<Vec<_>>();
            timing.sort_by(|a, b| a.offset_s.total_cmp(&b.offset_s));
            for c in timing {
                ensure!(
                    (picture_end - c.offset_s).abs() < 0.5 / t.fps,
                    "Close timeline gaps and overlapping picture edits."
                );
                picture_end = c.end();
            }
            ensure!(
                (picture_end - b.duration_s).abs() < 0.5 / t.fps,
                "Cover the entire beat with picture."
            );
            for c in &b.clips {
                let m = library
                    .by_id(&c.media_id)
                    .context("Use media from this project only.")?;
                ensure!(editable(m), "Reference media cannot be used in an edit.");
                let available = if m.probe.fps > 0. || m.probe.channels > 0 {
                    m.probe.duration
                } else {
                    14400.
                };
                ensure!(
                    within(c.in_s, c.out_s, available)
                        && within(c.offset_s, c.end(), b.duration_s)
                        && (0.125..=8.).contains(&c.speed)
                        && (0.1..=8.).contains(&c.punch_in)
                        && (-96.0..=24.).contains(&c.gain_db),
                    "Check clip bounds and playback settings."
                );
                if c.picture() || c.track == Track::Overlay {
                    ensure!(m.probe.video_codec.is_some(), "Choose a picture source.")
                } else {
                    ensure!(m.probe.channels > 0, "Choose an audio source.")
                }
            }
            let mut end_s = 0.;
            for cue in &b.cues {
                ensure!(
                    within(cue.at_s, cue.end_s, b.duration_s)
                        && cue.at_s >= end_s - 1e-6
                        && !cue.text.trim().is_empty()
                        && !cue.text.contains("\n\n"),
                    "Use non-overlapping captions inside the beat."
                );
                end_s = cue.end_s;
            }
            for g in &b.motion_graphics {
                ensure!(
                    within(g.at_s, g.at_s + g.duration_s, b.duration_s)
                        && !g.text.trim().is_empty()
                        && g.text.chars().count() <= 240,
                    "Shorten the graphic or move it inside the beat."
                );
            }
            for fx in &b.sfx {
                ensure!(
                    (0.0..b.duration_s).contains(&fx.at_s) && (-96.0..=12.).contains(&fx.gain_db),
                    "Check sound effect time and level."
                );
            }
        }
        let mut flagged = HashSet::new();
        for flag in &self.flagged_lines {
            ensure!(
                flagged.insert(flag.line) && library.lines.iter().any(|l| l.number == flag.line),
                "Each flag must name a different script line."
            );
            if flag.reason == GapReason::MissingFootage {
                ensure!(
                    missing.contains(&flag.line),
                    "This line has footage. Choose a take or mark it as skipped."
                );
            }
        }
        ensure!(
            missing.is_subset(&flagged)
                && library
                    .lines
                    .iter()
                    .all(|l| covered.contains(&l.number) || flagged.contains(&l.number)),
            "Each script line must be covered or flagged."
        );
        if let Some(music) = &self.music {
            let source = library
                .by_id(&music.media_id)
                .context("Choose music from this project.")?;
            ensure!(
                editable(source)
                    && source.probe.channels > 0
                    && (0.0..source.probe.duration).contains(&music.in_s)
                    && (-60.0..=0.).contains(&music.duck_db)
                    && (-96.0..=12.).contains(&music.gain_db),
                "Check the music and ducking settings."
            );
        }
        Ok(())
    }
}
