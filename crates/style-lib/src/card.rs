use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use std::path::Path;
use uuid::Uuid;

macro_rules! category {
    ($name:ident, $($item:ident),+) => {
        #[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize,JsonSchema)]
        #[serde(rename_all="snake_case")]
        pub enum $name {$($item),+}
    };
}
category!(HookPattern, Question, BoldClaim, ResultFirst);
category!(Position, Top, Center, CenterLower, Bottom);
category!(Animation, Pop, Static, Highlight);
category!(Case, Upper, Sentence, Lower);
category!(Ease, FastOut, Smooth, Linear);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pacing {
    pub median_shot_s: f64,
    pub p90_shot_s: f64,
    pub cuts_per_min: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    pub first_cut_s: f64,
    pub text_on_screen_in_first_3s: bool,
    pub pattern: HookPattern,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Captions {
    pub present: bool,
    pub words_per_line: f64,
    pub position: Position,
    pub animation: Animation,
    pub case: Case,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    pub punch_in_rate_per_min: f64,
    pub zoom_ease: Ease,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Transitions {
    pub hard_cut_ratio: f64,
    pub whip_ratio: f64,
    pub other: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Color {
    pub contrast: f64,
    pub saturation: f64,
    pub warmth: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sound {
    pub music_energy: f64,
    pub sfx_per_min: f64,
    pub music_ducking_db: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Length {
    pub typical: f64,
}

fn valid_name(value: &str) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= 64
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || " -_&'()".contains(c))
}
fn read_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?;
    if !valid_name(&name) {
        return Err(serde::de::Error::custom(
            "Use a short label without file paths or links.",
        ));
    }
    Ok(name)
}

/// A card is deliberately a closed set of scalars. There is no extension map
/// for free-form metadata and no reference filename, keyframe or transcript.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StyleCard {
    pub id: Uuid,
    #[serde(deserialize_with = "read_name")]
    #[schemars(length(min = 1, max = 64), regex(pattern = r"^[\p{L}\p{N} _&'()\-]+$"))]
    pub name: String,
    pub source_count: u32,
    pub pacing: Pacing,
    pub hook: Hook,
    pub captions: Captions,
    pub camera: Camera,
    pub transitions: Transitions,
    pub color: Color,
    pub audio: Sound,
    pub length_s: Length,
    pub broll_cover_ratio: f64,
}
impl StyleCard {
    pub fn schema() -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(Self)).unwrap()
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            valid_name(&self.name),
            "Give this style a name without links or paths."
        );
        let finite_positive = |v: f64| v.is_finite() && v > 0.;
        ensure!(
            finite_positive(self.pacing.median_shot_s)
                && self.pacing.p90_shot_s.is_finite()
                && self.pacing.p90_shot_s >= self.pacing.median_shot_s
                && finite_positive(self.length_s.typical),
            "Check the style's shot and video lengths."
        );
        for v in [
            self.hook.first_cut_s,
            self.pacing.cuts_per_min,
            self.captions.words_per_line,
            self.camera.punch_in_rate_per_min,
            self.audio.sfx_per_min,
        ] {
            ensure!(
                v.is_finite() && v >= 0.,
                "Style rates must be finite and nonnegative."
            );
        }
        let transitions = &self.transitions;
        for value in [
            transitions.hard_cut_ratio,
            transitions.whip_ratio,
            transitions.other,
            self.color.contrast,
            self.color.saturation,
            self.audio.music_energy,
            self.broll_cover_ratio,
        ] {
            ensure!(
                (0.0..=1.0000001).contains(&value),
                "Check the proportions in the style card."
            );
        }
        ensure!(
            (transitions.hard_cut_ratio + transitions.whip_ratio + transitions.other - 1.).abs()
                < 1e-6,
            "Transition proportions must add up to one."
        );
        ensure!(
            (-1.0..=1.).contains(&self.color.warmth)
                && (-60.0..=0.).contains(&self.audio.music_ducking_db),
            "Check the color and mixing settings."
        );
        Ok(())
    }
    pub(crate) fn identified(mut self) -> Result<Self> {
        self.validate()?;
        self.id = Uuid::nil();
        self.id = Uuid::new_v5(&Uuid::NAMESPACE_OID, &serde_json::to_vec(&self)?);
        Ok(self)
    }
    pub fn save(&self, directory: &Path) -> Result<()> {
        self.validate()?;
        std::fs::create_dir_all(directory)?;
        project::save_json(&directory.join(format!("{}.json", self.id)), self)
    }
    pub fn read(file: &Path) -> Result<Self> {
        ensure!(
            file.metadata()?.len() <= 32 * 1024,
            "This file is too large for a style. Select a StyleCard JSON."
        );
        let card: Self = serde_json::from_slice(&std::fs::read(file)?)?;
        card.validate()?;
        Ok(card)
    }
    pub fn meets_pacing(&self, median: f64, strength: f64) -> bool {
        strength < 1. || ((median / self.pacing.median_shot_s) - 1.).abs() <= 0.25
    }
}

/// Weighted means are computed once, in stable ID order. Every categorical
/// field comes from the strongest participant, including ties broken by ID.
pub fn blend(name: &str, inputs: &[(&StyleCard, f64)]) -> Result<StyleCard> {
    let mut cards = vec![];
    for &(card, weight) in inputs {
        ensure!(
            weight.is_finite() && weight >= 0.,
            "Choose nonnegative blend weights."
        );
        if weight > 0. {
            card.validate()?;
            cards.push((card, weight));
        }
    }
    cards.sort_by(|a, b| a.0.id.cmp(&b.0.id).then_with(|| a.1.total_cmp(&b.1)));
    let total = cards.iter().map(|(_, w)| w).sum::<f64>();
    ensure!(
        total > 0. && total.is_finite(),
        "Select at least one style with a positive weight."
    );
    let strongest = cards.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
    let mut c = strongest.clone();
    c.name = name.to_owned();
    c.source_count = cards
        .iter()
        .try_fold(0u32, |n, (card, _)| n.checked_add(card.source_count))
        .ok_or_else(|| anyhow::anyhow!("Too many style sources. Use fewer cards."))?;
    macro_rules! average {
        ($($($field:ident).+),+ $(,)?)=>{$(
            c.$($field).+ = cards.iter().map(|(card,w)|card.$($field).+ * (w/total)).sum::<f64>();
        )+}
    }
    average!(
        pacing.median_shot_s,
        pacing.p90_shot_s,
        pacing.cuts_per_min,
        hook.first_cut_s,
        captions.words_per_line,
        camera.punch_in_rate_per_min,
        transitions.hard_cut_ratio,
        transitions.whip_ratio,
        transitions.other,
        color.contrast,
        color.saturation,
        color.warmth,
        audio.music_energy,
        audio.sfx_per_min,
        audio.music_ducking_db,
        length_s.typical,
        broll_cover_ratio
    );
    c.identified()
}
