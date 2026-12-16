use media_brain::{Bin, Media};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
    !media_brain::reference_path(&m.path)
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
}
