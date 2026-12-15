//! Three-second openings sourced from recorded speech, demonstrations and B-roll.
use crate::{
    Brief, Caption, Clip, EditPlan, Gap, GapReason, Graphic, GraphicKind, Reframe, Role, Strategy,
    Target, Track, Transition,
};
use anyhow::{Context, Result, ensure};
use media_brain::{Bin, Library};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    pub media_id: String,
    pub in_s: f64,
    pub line: Option<usize>,
    pub words: String,
    pub title: String,
    pub reason: String,
    pub duration_s: f64,
}

pub fn hooks(lib: &Library) -> Vec<Hook> {
    let inferred;
    let lines = if lib.lines.is_empty() {
        inferred = crate::script_from_footage(lib);
        &inferred
    } else {
        &lib.lines
    };
    let mut list = vec![];
    let mut used = HashSet::new();
    for line in lines {
        if let Some(take) = line.matches.first()
            && let Some(m) = lib.by_id(&take.media_id)
            && crate::playable(m)
            && m.probe.duration >= 3.
            && take.end - take.start <= 3.
        {
            let start =
                ((take.start - 0.125).min(m.probe.duration - 3.).max(0.) * 24.).floor() / 24.;
            if !used.insert((m.id.clone(), (start * 24.) as u64)) {
                continue;
            }
            list.push(Hook {
                media_id: m.id.clone(),
                in_s: start,
                line: (!lib.lines.is_empty()).then_some(line.number),
                words: line.text.clone(),
                title: line
                    .text
                    .split_whitespace()
                    .take(7)
                    .collect::<Vec<_>>()
                    .join(" "),
                reason: if line.text.ends_with('?') {
                    "Start with a question viewers can answer."
                } else if line.number == lines.len() {
                    "Lead with the invitation."
                } else {
                    "Open on the speaker's own words."
                }
                .into(),
                duration_s: 3.,
            });
        }
    }
    for pass in 0..5 {
        for media in lib
            .media
            .iter()
            .filter(|m| crate::playable(m) && m.probe.duration >= 3. && m.bin != Bin::TalkingHead)
        {
            let time = media
                .visual
                .clicks
                .first()
                .map(|p| p.at - 0.9)
                .unwrap_or(0.);
            let start = if pass == 0 {
                time.clamp(0., media.probe.duration - 3.)
            } else {
                (media.probe.duration - 3.) * pass as f64 / 4.
            };
            let start = (start * 24.).floor() / 24.;
            if !used.insert((media.id.clone(), (start * 24.) as u64)) {
                continue;
            }
            let (title, reason) = match media.bin {
                Bin::ScreenRecording => (
                    "See it in action",
                    "Show a real interaction before the explanation.",
                ),
                _ => ("A closer look", "Make the first detail carry the story."),
            };
            list.push(Hook {
                media_id: media.id.clone(),
                in_s: start,
                line: None,
                words: String::new(),
                title: title.into(),
                reason: reason.into(),
                duration_s: 3.,
            });
            if list.len() >= 10 {
                break;
            }
        }
        if list.len() >= 10 {
            break;
        }
    }
    list.truncate(10);
    list
}
impl Hook {
    pub fn beat(&self, lib: &Library, brief: &Brief) -> Result<crate::Beat> {
        let media = lib
            .by_id(&self.media_id)
            .context("Relink the opening shot first.")?;
        ensure!(
            crate::playable(media)
                && self.in_s >= 0.
                && self.duration_s == 3.
                && self.in_s + 3. <= media.probe.duration + 1e-6
                && !self.title.trim().is_empty()
                && self.title.chars().count() <= 100,
            "Choose a three-second opening from this project."
        );
        let visual = Clip {
            media_id: media.id.clone(),
            in_s: self.in_s,
            out_s: self.in_s + 3.,
            offset_s: 0.,
            track: if media.bin == Bin::TalkingHead {
                Track::ARoll
            } else {
                Track::BRoll
            },
            speed: 1.,
            reframe: if media.bin == Bin::ScreenRecording {
                Reframe::FollowCursor
            } else {
                Reframe::TrackSubject
            },
            punch_in: 1.,
            transition_in: Transition::Cut,
            gain_db: 0.,
        };
        let mut clips = vec![visual.clone()];
        let mut cues = vec![];
        if !self.words.is_empty() {
            let words: Vec<_> = media
                .words
                .iter()
                .filter(|w| w.start >= self.in_s - 1e-6 && w.end <= self.in_s + 3. + 1e-6)
                .take(self.words.split_whitespace().count())
                .collect();
            ensure!(!words.is_empty(), "Choose an opening with recorded speech.");
            let end = (words.last().unwrap().end + 0.08).min(visual.out_s);
            clips.push(Clip {
                track: Track::Voice,
                out_s: end,
                ..visual
            });
            for group in words.chunks(4) {
                cues.push(Caption {
                    at_s: (group[0].start - self.in_s).max(0.),
                    end_s: (group.last().unwrap().end - self.in_s).min(3.),
                    text: group
                        .iter()
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" "),
                });
            }
        }
        let title = if !brief.look().intro.trim().is_empty() {
            &brief.look().intro
        } else if !brief.title.trim().is_empty() {
            &brief.title
        } else {
            &self.title
        };
        Ok(crate::Beat {
            role: Role::Hook,
            script_line: self.line,
            duration_s: 3.,
            clips,
            captions: true,
            cues,
            motion_graphics: vec![Graphic {
                kind: GraphicKind::Title,
                text: title.chars().take(100).collect(),
                at_s: 0.,
                duration_s: 1.25,
            }],
            sfx: vec![],
        })
    }
    pub fn preview(&self, lib: &Library, brief: &Brief) -> Result<EditPlan> {
        let plan = EditPlan {
            id: "v1".into(),
            strategy: Strategy::Custom,
            rationale: self.reason.clone(),
            target: Target {
                aspect: brief.aspect,
                duration_s: 3.,
                fps: 24.,
                loudness_lufs: brief.loudness_lufs,
                style_card: None,
                style_strength: 0.,
                median_shot_s: None,
            },
            beats: vec![self.beat(lib, brief)?],
            flagged_lines: lib
                .lines
                .iter()
                .filter(|l| Some(l.number) != self.line)
                .map(|l| Gap {
                    line: l.number,
                    reason: if l.matches.is_empty() {
                        GapReason::MissingFootage
                    } else {
                        GapReason::ShortVersion
                    },
                })
                .collect(),
            music: None,
            thumbnail_frames_s: vec![1.5],
        };
        plan.validate(lib)?;
        Ok(plan)
    }
}
