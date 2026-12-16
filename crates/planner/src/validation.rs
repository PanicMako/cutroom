//! One validator for the editor, rule planner and external agents. A structured
//! issue identifies the offending field without embedding source data in errors.
use crate::{EditPlan, GapReason, Track, editable};
use anyhow::Result;
use media_brain::Library;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{collections::HashSet, fmt};

#[derive(Debug, Serialize)]
pub struct PlanIssue {
    pub field: String,
    pub beat: Option<usize>,
    pub rule: &'static str,
    pub correction: String,
}
impl PlanIssue {
    pub fn new(
        field: impl Into<String>,
        rule: &'static str,
        correction: impl Into<String>,
    ) -> Self {
        let field = field.into();
        let beat = field
            .strip_prefix("beats[")
            .and_then(|s| s.split_once(']'))
            .and_then(|(v, _)| v.parse::<usize>().ok())
            .and_then(|i| i.checked_add(1));
        Self {
            field: format!("plan.{field}"),
            beat,
            rule,
            correction: correction.into(),
        }
    }
    pub fn decode<T: DeserializeOwned>(value: &Value) -> Result<T> {
        serde_path_to_error::deserialize(value.clone()).map_err(|err| {
            let mut field = err.path().to_string().trim_matches('.').to_owned();
            // Only report schema keys. Never send the program's raw serde error
            // back to the agent, since that may contain arbitrary supplied data.
            let message = err.inner().to_string();
            let missing = message.starts_with("missing field");
            let unknown = message.starts_with("unknown field");
            if (missing || unknown)
                && let Some(key) = message.split(char::from(96)).nth(1)
                && !key.is_empty()
                && key.len() <= 64
                && key.chars().all(|v| v.is_ascii_alphanumeric() || v == '_')
                && field.rsplit('.').next() != Some(key)
            {
                if !field.is_empty() {
                    field.push('.');
                }
                field.push_str(key);
            }
            if field.is_empty()
                || field.len() > 180
                || !field
                    .chars()
                    .all(|v| v.is_ascii_alphanumeric() || "_[].".contains(v))
            {
                field = "input".into();
            }
            let (rule, fix) = if missing {
                ("required", "Provide this field in the plan.")
            } else if unknown {
                (
                    "unknown_field",
                    "Remove this field. Only documented EditPlan properties are allowed.",
                )
            } else if message.starts_with("unknown variant") {
                (
                    "enum",
                    "Use an exact enum value from the tool schema in snake_case.",
                )
            } else {
                (
                    "type",
                    "Use the value type and structure shown in the tool schema.",
                )
            };
            Self::new(field, rule, fix).into()
        })
    }
}
impl fmt::Display for PlanIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.correction)
    }
}
impl std::error::Error for PlanIssue {}

macro_rules! check {
    ($condition:expr, $field:expr, $rule:literal, $($text:tt)+) => {
        let valid: bool = $condition;
        if !valid {
            return Err(PlanIssue::new($field,$rule,format!($($text)+)).into());
        }
    }
}

impl EditPlan {
    pub fn validate(&self, library: &Library) -> Result<()> {
        let t = &self.target;
        check!(
            (1..=10).any(|n| self.id == format!("v{n}")),
            "id",
            "version",
            "Choose a version from v1 through v10."
        );
        check!(
            !self.rationale.trim().is_empty()
                && !self.rationale.contains(['\n', '\r'])
                && self.rationale.chars().count() <= 200,
            "rationale",
            "one_line",
            "Give the version a one-line explanation of 1 to 200 characters."
        );
        check!(
            (1.0..=120.).contains(&t.fps),
            "target.fps",
            "range",
            "Choose a frame rate from 1 to 120."
        );
        check!(
            (0.1..=14400.).contains(&t.duration_s),
            "target.duration_s",
            "range",
            "Use a target between 0.1 and 14400 seconds."
        );
        check!(
            (-36.0..=-5.).contains(&t.loudness_lufs),
            "target.loudness_lufs",
            "range",
            "Set loudness from −36 to −5 LUFS."
        );
        check!(
            (0.0..=1.).contains(&t.style_strength),
            "target.style_strength",
            "range",
            "Use a style strength from 0 to 1."
        );
        check!(
            t.median_shot_s.is_none_or(|v| v.is_finite() && v > 0.),
            "target.median_shot_s",
            "positive",
            "Set a positive median shot length in seconds."
        );
        check!(
            !self.beats.is_empty(),
            "beats",
            "required",
            "Add at least one beat with picture."
        );
        check!(
            self.thumbnail_frames_s.len() <= 3,
            "thumbnail_frames_s",
            "count",
            "Choose at most three thumbnail times."
        );
        for (i, &at) in self.thumbnail_frames_s.iter().enumerate() {
            check!(
                (0.0..t.duration_s).contains(&at),
                format!("thumbnail_frames_s[{i}]"),
                "range",
                "Choose a frame from 0 up to but excluding {} seconds.",
                t.duration_s
            );
        }
        let missing: HashSet<_> = library.missing().map(|l| l.number).collect();
        let mut covered = HashSet::new();
        let within =
            |at: f64, end: f64, duration: f64| at >= 0. && end > at && end <= duration + 1e-5;
        for (i, b) in self.beats.iter().enumerate() {
            let base = format!("beats[{i}]");
            check!(
                b.duration_s >= 1. / t.fps,
                format!("{base}.duration_s"),
                "minimum_frame",
                "A beat needs at least one frame ({:.6} s).",
                1. / t.fps
            );
            if let Some(n) = b.script_line {
                check!(
                    library.lines.iter().any(|l| l.number == n),
                    format!("{base}.script_line"),
                    "script_line",
                    "Use a line number returned by script_coverage or omit the script line."
                );
                covered.insert(n);
            }
            let mut picture = vec![];
            for (j, c) in b.clips.iter().enumerate() {
                let p = format!("{base}.clips[{j}]");
                let m=library.by_id(&c.media_id).filter(|m|editable(m))
                    .ok_or_else(|| PlanIssue::new(format!("{p}.media_id"),"indexed_source","Choose an editable media ID from summary. Reference footage is excluded."))?;
                let available = if m.probe.fps > 0. || m.probe.channels > 0 {
                    m.probe.duration
                } else {
                    14400.
                };
                check!(
                    c.in_s >= 0. && c.in_s < available,
                    format!("{p}.in_s"),
                    "source_start",
                    "Start between 0 and the source end at {available:.3} s."
                );
                check!(
                    within(c.in_s, c.out_s, available),
                    format!("{p}.out_s"),
                    "source_end",
                    "End after {:.3} s and at or before the source end at {available:.3} s.",
                    c.in_s
                );
                check!(
                    (0.125..=8.).contains(&c.speed),
                    format!("{p}.speed"),
                    "range",
                    "Use a speed between 0.125 and 8."
                );
                check!(
                    within(c.offset_s, c.end(), b.duration_s),
                    format!("{p}.offset_s"),
                    "beat_bounds",
                    "The {:.4} s clip must fit inside this {:.4} s beat. Use a nonnegative offset or shorten its trim.",
                    c.duration(),
                    b.duration_s
                );
                check!(
                    (0.1..=8.).contains(&c.punch_in),
                    format!("{p}.punch_in"),
                    "range",
                    "Set picture scale from 0.1 to 8."
                );
                check!(
                    (-96.0..=24.).contains(&c.gain_db),
                    format!("{p}.gain_db"),
                    "range",
                    "Use a clip gain from −96 to 24 dB."
                );
                if c.picture() || c.track == Track::Overlay {
                    check!(
                        m.probe.video_codec.is_some(),
                        format!("{p}.media_id"),
                        "picture_source",
                        "Choose video or a still image for a picture track."
                    );
                } else {
                    check!(
                        m.probe.channels > 0,
                        format!("{p}.media_id"),
                        "audio_source",
                        "Choose a source with audio channels."
                    );
                }
                if c.picture() {
                    picture.push((j, c));
                }
            }
            picture.sort_by(|a, b| a.1.offset_s.total_cmp(&b.1.offset_s));
            let mut end = 0.;
            for (j, c) in picture {
                check!(
                    (end - c.offset_s).abs() < 0.5 / t.fps,
                    format!("{base}.clips[{j}].offset_s"),
                    "contiguous_picture",
                    "Place this picture at {end:.6} s to avoid a gap or overlap."
                );
                end = c.end();
            }
            check!(
                (end - b.duration_s).abs() < 0.5 / t.fps,
                format!("{base}.clips"),
                "picture_duration",
                "Picture ends at {end:.6} s. Cover this entire {:.6} s beat with picture.",
                b.duration_s
            );
            let mut previous = 0.;
            for (j, c) in b.cues.iter().enumerate() {
                let p = format!("{base}.cues[{j}]");
                check!(
                    c.at_s >= previous - 1e-6 && c.at_s >= 0. && c.at_s < b.duration_s,
                    format!("{p}.at_s"),
                    "cue_start",
                    "Start this cue at or after {previous:.6} s and inside the beat."
                );
                check!(
                    within(c.at_s, c.end_s, b.duration_s),
                    format!("{p}.end_s"),
                    "cue_end",
                    "End after {:.6} s and no later than {:.6} s.",
                    c.at_s,
                    b.duration_s
                );
                check!(
                    !c.text.trim().is_empty() && !c.text.contains("\n\n"),
                    format!("{p}.text"),
                    "cue_text",
                    "Enter a caption with no blank lines."
                );
                previous = c.end_s;
            }
            for (j, g) in b.motion_graphics.iter().enumerate() {
                let p = format!("{base}.motion_graphics[{j}]");
                check!(
                    g.at_s >= 0. && g.at_s < b.duration_s,
                    format!("{p}.at_s"),
                    "graphic_start",
                    "Use a beat-relative time inside this {:.4} s beat.",
                    b.duration_s
                );
                check!(
                    within(g.at_s, g.at_s + g.duration_s, b.duration_s),
                    format!("{p}.duration_s"),
                    "graphic_duration",
                    "Use a positive duration of at most {:.6} s.",
                    b.duration_s - g.at_s
                );
                check!(
                    !g.text.trim().is_empty() && g.text.chars().count() <= 240,
                    format!("{p}.text"),
                    "graphic_text",
                    "Enter 1 to 240 characters for the graphic."
                );
            }
            for (j, fx) in b.sfx.iter().enumerate() {
                check!(
                    (0.0..b.duration_s).contains(&fx.at_s),
                    format!("{base}.sfx[{j}].at_s"),
                    "effect_start",
                    "Place the effect inside this {:.3} s beat.",
                    b.duration_s
                );
                check!(
                    (-96.0..=12.).contains(&fx.gain_db),
                    format!("{base}.sfx[{j}].gain_db"),
                    "range",
                    "Use an effect gain from −96 to 12 dB."
                );
            }
        }
        check!(
            (self.duration() - t.duration_s).abs() < 0.5 / t.fps,
            "target.duration_s",
            "beat_total",
            "Your beats total {:.6} s. Adjust them to fill the {:.6} s target within half a frame.",
            self.duration(),
            t.duration_s
        );
        let mut flagged = HashSet::new();
        for (i, g) in self.flagged_lines.iter().enumerate() {
            check!(
                flagged.insert(g.line) && library.lines.iter().any(|l| l.number == g.line),
                format!("flagged_lines[{i}].line"),
                "unique_gap",
                "Use each script line number at most once in flagged_lines."
            );
            check!(
                g.reason != GapReason::MissingFootage || missing.contains(&g.line),
                format!("flagged_lines[{i}].reason"),
                "gap_reason",
                "Line {} has footage. Choose a take or another reason for skipping it.",
                g.line
            );
        }
        for l in &library.lines {
            check!(
                flagged.contains(&l.number)
                    || (covered.contains(&l.number) && !missing.contains(&l.number)),
                "flagged_lines",
                "script_coverage",
                "{} line {}.",
                if missing.contains(&l.number) {
                    "Flag missing footage for"
                } else {
                    "Cover or flag script"
                },
                l.number
            );
        }
        if let Some(music) = &self.music {
            let source = library
                .by_id(&music.media_id)
                .filter(|m| editable(m) && m.probe.channels > 0)
                .ok_or_else(|| {
                    PlanIssue::new(
                        "music.media_id",
                        "audio_source",
                        "Choose an editable audio source from summary.",
                    )
                })?;
            check!(
                (0.0..source.probe.duration).contains(&music.in_s),
                "music.in_s",
                "music_start",
                "Start the music inside its {:.3} s duration.",
                source.probe.duration
            );
            check!(
                (-60.0..=0.).contains(&music.duck_db),
                "music.duck_db",
                "range",
                "Use a ducking level from −60 to 0 dB."
            );
            check!(
                (-96.0..=12.).contains(&music.gain_db),
                "music.gain_db",
                "range",
                "Use a music level from −96 to 12 dB."
            );
        }
        Ok(())
    }
}
