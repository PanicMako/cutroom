//! Portable creative choices. A template holds timing, shot types and look,
//! never the cut's dialogue, source paths or rendered media.
use crate::{Aspect, Brief, Clip, EditPlan, Role, Transition};
use anyhow::{Context, Result, ensure};
use media_brain::{Bin, Library};
use project::{Project, save_json};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use style_lib::StyleCard;

macro_rules! choice {
    ($ty:ident,$first:ident=$label:literal,$($v:ident=$s:literal),+) => {
        #[derive(Debug,Default,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
        #[serde(rename_all="snake_case")]
        pub enum $ty {#[default] $first,$($v),+}
        impl $ty {
            pub const ALL:&'static [Self]=&[Self::$first,$(Self::$v),+];
            pub fn label(self) -> &'static str {match self{Self::$first=>$label,$(Self::$v=>$s),+}}
        }
    };
}
choice!(
    Builtin,
    Product = "Product launch",
    Reel = "Reel",
    Explainer = "YouTube explainer",
    Testimonial = "Testimonial",
    Podcast = "Podcast clip",
    Changelog = "Changelog update"
);
choice!(
    Platform,
    YouTube = "YouTube",
    Shorts = "Reels & Shorts",
    LinkedIn = "LinkedIn",
    X = "X",
    Product = "Product page",
    TikTok = "TikTok"
);
choice!(
    Loudness,
    Streaming = "Streaming",
    Social = "Social",
    Broadcast = "Broadcast",
    Podcast = "Podcast"
);
choice!(
    Tone,
    Confident = "Confident",
    Playful = "Playful",
    Calm = "Calm",
    Bold = "Bold"
);
choice!(
    Audience,
    Everyone = "Everyone",
    Customers = "Customers",
    Developers = "Developers",
    Team = "My team"
);
choice!(
    Goal,
    Launch = "Launch",
    Explain = "Explain",
    Sell = "Sell",
    Recap = "Recap"
);
choice!(
    CaptionLook,
    Standard = "Standard",
    Emphasis = "Bold words",
    Minimal = "Minimal",
    Center = "Centered"
);
choice!(
    MusicMood,
    Original = "Original",
    Quiet = "Calm",
    Energetic = "Energetic",
    Off = "No music"
);
choice!(
    Grade,
    Original = "Original",
    Warm = "Warm",
    Cool = "Cool",
    Contrast = "Contrast",
    Imported = "Custom LUT"
);
impl Platform {
    pub fn aspect(self) -> Aspect {
        match self {
            Self::Shorts | Self::TikTok => Aspect::Portrait,
            Self::LinkedIn => Aspect::Square,
            _ => Aspect::Wide,
        }
    }
    pub fn loudness(self) -> Loudness {
        match self {
            Self::LinkedIn | Self::X | Self::Product => Loudness::Social,
            _ => Loudness::Streaming,
        }
    }
}
impl Loudness {
    pub fn lufs(self) -> f64 {
        match self {
            Self::Streaming => -14.,
            Self::Social => -16.,
            Self::Broadcast => -23.,
            Self::Podcast => -16.,
        }
    }
}
impl Builtin {
    pub fn apply(self, brief: &mut Brief) {
        brief.builtin = self;
        brief.template = None;
        let (platform, tone, goal, audience, length, caption, mood) = match self {
            Self::Product => (
                Platform::YouTube,
                Tone::Confident,
                Goal::Launch,
                Audience::Everyone,
                None,
                CaptionLook::Standard,
                MusicMood::Original,
            ),
            Self::Reel => (
                Platform::Shorts,
                Tone::Playful,
                Goal::Sell,
                Audience::Everyone,
                Some(15.),
                CaptionLook::Emphasis,
                MusicMood::Energetic,
            ),
            Self::Explainer => (
                Platform::YouTube,
                Tone::Calm,
                Goal::Explain,
                Audience::Customers,
                Some(60.),
                CaptionLook::Minimal,
                MusicMood::Quiet,
            ),
            Self::Testimonial => (
                Platform::Product,
                Tone::Confident,
                Goal::Sell,
                Audience::Customers,
                Some(30.),
                CaptionLook::Standard,
                MusicMood::Quiet,
            ),
            Self::Podcast => (
                Platform::TikTok,
                Tone::Bold,
                Goal::Recap,
                Audience::Everyone,
                Some(30.),
                CaptionLook::Center,
                MusicMood::Off,
            ),
            Self::Changelog => (
                Platform::LinkedIn,
                Tone::Confident,
                Goal::Recap,
                Audience::Developers,
                Some(30.),
                CaptionLook::Minimal,
                MusicMood::Original,
            ),
        };
        brief.set_platform(platform);
        brief.tone = tone;
        brief.goal = goal;
        brief.audience = audience;
        brief.duration_s = length;
        brief.brand.captions = caption;
        brief.brand.music = mood;
        if self == Self::Podcast {
            brief.loudness_lufs = Loudness::Podcast.lufs();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrandKit {
    pub name: String,
    pub font: String,
    pub caption_font: String,
    pub captions: CaptionLook,
    pub foreground: String,
    pub background: String,
    pub accent: String,
    pub intro: String,
    pub outro: String,
    pub music: MusicMood,
    pub grade: Grade,
    /// Content address of a .cube file imported into the brand asset folder.
    pub lut: Option<String>,
    /// Content address of a graphic in the current library.
    pub logo: Option<String>,
    pub use_logo: bool,
}
impl Default for BrandKit {
    fn default() -> Self {
        Self {
            name: "Studio".into(),
            font: "Arial".into(),
            caption_font: "Arial".into(),
            captions: CaptionLook::Standard,
            foreground: "#FFFFFF".into(),
            background: "#10243B".into(),
            accent: "#FFCE52".into(),
            intro: String::new(),
            outro: String::new(),
            music: MusicMood::Original,
            grade: Grade::Original,
            lut: None,
            logo: None,
            use_logo: true,
        }
    }
}
impl BrandKit {
    pub fn validate(&self) -> Result<()> {
        let text = |s: &str| {
            !s.trim().is_empty()
                && s.chars().count() <= 80
                && !s.contains(['\n', '\r', '\0', '/', '\\'])
        };
        ensure!(
            [&self.name, &self.font, &self.caption_font]
                .iter()
                .all(|s| text(s)),
            "Use a short name and installed font families."
        );
        for color in [&self.foreground, &self.background, &self.accent] {
            ensure!(
                color.len() == 7
                    && color.starts_with('#')
                    && color[1..].bytes().all(|b| b.is_ascii_hexdigit()),
                "Enter colors as six hexadecimal digits after #."
            );
        }
        for s in [&self.intro, &self.outro] {
            ensure!(
                s.chars().count() <= 100 && !s.contains(['\r', '\n', '\0']),
                "Shorten the intro or ending to a single line."
            );
        }
        let address = |s: &String| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        ensure!(
            self.lut.as_ref().is_none_or(address)
                && self.logo.as_ref().is_none_or(address)
                && (self.grade != Grade::Imported || self.lut.is_some()),
            "Choose a logo or import the missing color look."
        );
        Ok(())
    }
    pub fn logo<'a>(&self, lib: &'a Library) -> Option<&'a media_brain::Media> {
        if !self.use_logo {
            return None;
        }
        lib.media
            .iter()
            .filter(|m| m.bin == Bin::Graphic && crate::editable(m))
            .min_by_key(|m| Some(&m.sha256) != self.logo.as_ref())
    }
    pub fn save(&self, p: &Project) -> Result<()> {
        self.validate()?;
        save_json(&p.scoped(Path::new("brand.json"))?, self)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShotPattern {
    pub bin: Bin,
    pub duration_s: f64,
    pub punch_in: f64,
    pub transition: Transition,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeatPattern {
    pub role: Role,
    pub line: Option<usize>,
    pub duration_s: f64,
    pub shots: Vec<ShotPattern>,
    pub captions: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub name: String,
    pub beats: Vec<BeatPattern>,
    pub aspect: Aspect,
    pub brand: BrandKit,
    pub style: Option<StyleCard>,
    pub strength: f64,
    pub beat_sync: bool,
    pub duck_db: f64,
    pub music_gain_db: Option<f64>,
    pub tone: Tone,
    pub audience: Audience,
    pub goal: Goal,
    pub platform: Platform,
    pub loudness_lufs: f64,
}
pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= 64
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " _-&'()".contains(c))
}
impl Template {
    pub fn capture(name: &str, plan: &EditPlan, lib: &Library, brief: &Brief) -> Result<Self> {
        plan.validate(lib)?;
        let beats = plan
            .beats
            .iter()
            .map(|beat| {
                let mut pictures = beat
                    .clips
                    .iter()
                    .filter(|c| c.picture())
                    .collect::<Vec<_>>();
                pictures.sort_by(|a, b| a.offset_s.total_cmp(&b.offset_s));
                let shots = pictures
                    .into_iter()
                    .map(|c| ShotPattern {
                        bin: lib.by_id(&c.media_id).unwrap().bin,
                        duration_s: c.duration(),
                        punch_in: c.punch_in,
                        transition: c.transition_in,
                    })
                    .collect();
                BeatPattern {
                    role: beat.role,
                    line: beat.script_line,
                    duration_s: beat.duration_s,
                    shots,
                    captions: beat.captions,
                }
            })
            .collect();
        // A saved logo or LUT is a content address in the creator's asset
        // library, independent of the source IDs and paths in this episode.
        let brand = brief.look().clone();
        let template = Self {
            name: name.trim().to_owned(),
            beats,
            aspect: plan.target.aspect,
            brand,
            style: brief.style.clone(),
            strength: brief.strength,
            beat_sync: brief.beat_sync,
            duck_db: plan.music.as_ref().map_or(0., |m| m.duck_db),
            music_gain_db: plan.music.as_ref().map(|m| m.gain_db),
            tone: brief.tone,
            audience: brief.audience,
            goal: brief.goal,
            platform: brief.platform,
            loudness_lufs: plan.target.loudness_lufs,
        };
        template.validate()?;
        Ok(template)
    }
    pub fn validate(&self) -> Result<()> {
        self.brand.validate()?;
        if let Some(style) = &self.style {
            style.validate()?;
        }
        ensure!(
            valid_name(&self.name)
                && !self.beats.is_empty()
                && self.beats.len() <= 10000
                && (0.1..=14400.).contains(&self.duration())
                && (-60.0..=0.).contains(&self.duck_db)
                && self
                    .music_gain_db
                    .is_none_or(|db| (-96.0..=12.).contains(&db))
                && (0.0..=1.).contains(&self.strength)
                && (-36.0..=-5.).contains(&self.loudness_lufs),
            "Check the template name, duration and mix."
        );
        for beat in &self.beats {
            let sum = beat.shots.iter().map(|s| s.duration_s).sum::<f64>();
            ensure!(
                !beat.shots.is_empty()
                    && beat.duration_s >= 1. / 120.
                    && (beat.duration_s - sum).abs() <= 0.042
                    && beat.shots.iter().all(|s| s.duration_s > 0.
                        && (0.1..=8.).contains(&s.punch_in)
                        && !matches!(s.bin, Bin::Graphic | Bin::Music)),
                "Check the timing and shot types in this template."
            );
        }
        Ok(())
    }
    pub fn duration(&self) -> f64 {
        self.beats.iter().map(|b| b.duration_s).sum()
    }
    pub fn apply(&self, brief: &mut Brief) -> Result<()> {
        self.validate()?;
        brief.aspect = self.aspect;
        brief.platform = self.platform;
        brief.loudness_lufs = self.loudness_lufs;
        brief.brand = self.brand.clone();
        brief.style = self.style.clone();
        brief.strength = self.strength;
        brief.duration_s = Some(self.duration());
        brief.beat_sync = self.beat_sync;
        brief.auto_duck = self.duck_db < 0.;
        brief.tone = self.tone;
        brief.audience = self.audience;
        brief.goal = self.goal;
        brief.hook_line = None;
        brief.hook = None;
        brief.template = Some(self.clone());
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeriesKit {
    pub name: String,
    pub brand: BrandKit,
    pub median_shot_s: f64,
    pub beat_sync: bool,
}
impl SeriesKit {
    pub fn capture(name: &str, plan: &EditPlan, brief: &Brief) -> Result<Self> {
        let times = plan
            .beats
            .iter()
            .flat_map(|b| b.clips.iter().filter(|c| c.picture()).map(Clip::duration))
            .collect::<Vec<_>>();
        let kit = Self {
            name: name.trim().into(),
            brand: brief.look().clone(),
            median_shot_s: style_lib::median(&times).context("Choose a finished edit.")?,
            beat_sync: brief.beat_sync,
        };
        kit.validate()?;
        Ok(kit)
    }
    pub fn validate(&self) -> Result<()> {
        self.brand.validate()?;
        ensure!(
            valid_name(&self.name) && (0.01..=14400.).contains(&self.median_shot_s),
            "Choose a series name and a valid pacing target."
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    pub templates: Vec<Template>,
    pub series: Vec<SeriesKit>,
    pub brands: Vec<BrandKit>,
}
impl Collection {
    pub fn load(folder: &Path) -> Result<Self> {
        let path = folder.join("library.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        ensure!(
            path.metadata()?.len() <= 16 * 1024 * 1024,
            "The template collection is too large. Move older templates to an archive."
        );
        let collection: Self = serde_json::from_slice(&fs::read(path)?)?;
        collection.validate()?;
        Ok(collection)
    }
    fn validate(&self) -> Result<()> {
        for item in &self.templates {
            item.validate()?;
        }
        for item in &self.series {
            item.validate()?;
        }
        for item in &self.brands {
            item.validate()?;
        }
        Ok(())
    }
    pub fn save(&self, folder: &Path) -> Result<PathBuf> {
        self.validate()?;
        fs::create_dir_all(folder)?;
        let path = folder.join("library.json");
        save_json(&path, self)?;
        Ok(path)
    }
    pub fn add_template(&mut self, item: Template) {
        self.templates.retain(|s| s.name != item.name);
        self.templates.push(item);
    }
    pub fn add_series(&mut self, item: SeriesKit) {
        self.series.retain(|s| s.name != item.name);
        self.series.push(item);
    }
    pub fn add_brand(&mut self, item: BrandKit) {
        self.brands.retain(|s| s.name != item.name);
        self.brands.push(item);
    }
}

/// Feed numeric observations to the preference learner. This is deliberately
/// independent of the filenames, script and source media stored in the plan.
pub fn observation(plan: &EditPlan, brief: &Brief) -> Result<StyleCard> {
    let mut card = brief
        .style
        .clone()
        .unwrap_or_else(|| style_lib::starters()[3].clone());
    let pictures = plan
        .beats
        .iter()
        .flat_map(|b| b.clips.iter().filter(|c| c.picture()))
        .collect::<Vec<_>>();
    let mut durations = pictures.iter().map(|c| c.duration()).collect::<Vec<_>>();
    let total = plan.duration();
    card.pacing.median_shot_s =
        style_lib::median(&durations).context("Pick a version with picture.")?;
    card.hook.first_cut_s = durations[0];
    durations.sort_by(f64::total_cmp);
    card.pacing.p90_shot_s =
        durations[(durations.len() - 1) * 9 / 10].max(card.pacing.median_shot_s);
    card.pacing.cuts_per_min = 60. * (durations.len() - 1) as f64 / total;
    card.length_s.typical = total;
    card.broll_cover_ratio = (pictures
        .iter()
        .filter(|c| c.track == crate::Track::BRoll)
        .map(|c| c.duration())
        .sum::<f64>()
        / total)
        .clamp(0., 1.);
    card.camera.punch_in_rate_per_min =
        60. * pictures.iter().filter(|c| c.punch_in > 1.).count() as f64 / total;
    let captions = plan.cues();
    card.captions.present = !captions.is_empty();
    card.captions.words_per_line = captions
        .iter()
        .map(|c| c.text.split_whitespace().count())
        .sum::<usize>() as f64
        / captions.len().max(1) as f64;
    card.audio.music_energy = plan
        .music
        .as_ref()
        .map_or(0., |m| ((m.gain_db + 30.) / 30.).clamp(0., 1.));
    card.audio.music_ducking_db = plan.music.as_ref().map_or(0., |m| m.duck_db);
    card.validate()?;
    Ok(card)
}
