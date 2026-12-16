//! An alternate spelling of an EditPlan for small-context agents. Every shot,
//! trim, spoken take, beat role, graphic, gap and music choice is explicit.
//! No candidate search, editing policy or rule planner runs during expansion.
use anyhow::Result;
use media_brain::{Bin, Library, Media};
use planner::{
    Beat, Brief, Caption, Clip, EditPlan, Gap, Graphic, Music, PlanIssue, Reframe, Role, Sfx,
    Strategy, Target, Track, Transition, review::PlanEvidence,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default, Clone)]
pub(crate) struct Reads {
    pub index: Arc<AtomicBool>,
    pub brief: Arc<AtomicBool>,
    pub candidates: Arc<AtomicBool>,
}
impl Reads {
    pub fn evidence(&self, notation: &'static str) -> PlanEvidence {
        PlanEvidence {
            index_read: self.index.load(Ordering::Acquire),
            brief_read: self.brief.load(Ordering::Acquire),
            source: if notation == "prepared" {
                "prepare_versions"
            } else if self.candidates.load(Ordering::Acquire) {
                "candidate"
            } else {
                "direct"
            },
            validated: notation != "prepared",
            notation,
        }
    }
}
pub(crate) struct Checked {
    pub after: EditPlan,
    pub before: Option<EditPlan>,
    pub evidence: PlanEvidence,
    pub reference: String,
}
#[derive(Default)]
pub(crate) struct Drafts {
    pub reads: Reads,
    pub viewed: HashMap<String, EditPlan>,
    pub checked: HashMap<String, Checked>,
    pub saved: HashMap<String, EditPlan>,
    pub compare: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Storyboard {
    id: String,
    strategy: Strategy,
    rationale: String,
    /// The ordered beats and picture trims are the complete edit list.
    beats: Vec<Scene>,
    flagged_lines: Vec<Gap>,
    music: Option<Music>,
    thumbnail_frames_s: Vec<f64>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Scene {
    role: Role,
    script_line: Option<usize>,
    /// Select a recorded match from the guide, e.g. "3.1" for line 3 take 1.
    /// Omit for a silent beat. Word times supply exact caption cues.
    voice: Option<String>,
    /// Consecutive cuts. Their durations sum to the beat length.
    pictures: Vec<Shot>,
    #[serde(default)]
    motion_graphics: Vec<Graphic>,
    #[serde(default)]
    sfx: Vec<Sfx>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Shot {
    /// An indexed media ID or its short alias in the authoring guide.
    media_id: String,
    #[serde(default)]
    in_s: f64,
    duration_s: f64,
    transition_in: Option<Transition>,
    punch_in: Option<f64>,
    reframe: Option<Reframe>,
}

pub(crate) fn extend_schema(tools: &mut [Value]) {
    let mut small = serde_json::to_value(schemars::schema_for!(Storyboard)).unwrap();
    let defs = small.as_object_mut().unwrap().remove("$defs").unwrap();
    for tool in tools {
        let write = tool["name"] == "write_plan";
        if !write && tool["name"] != "validate_plan" {
            continue;
        }
        let schema = &mut tool["inputSchema"];
        let long = schema["properties"]["plan"].take();
        schema["$defs"]
            .as_object_mut()
            .unwrap()
            .extend(defs.as_object().unwrap().clone());
        schema["properties"]["plan"] = json!({"anyOf":[long,small]});
        if write {
            schema["properties"]["validation_id"] = json!({"type":"string","description":"The validation_id just returned by validate_plan. Saves exactly those decisions."});
            schema["required"] = json!([]);
            schema["oneOf"] = json!([{"required":["validation_id"]},{"required":["plan"]}]);
            tool["description"] = json!(
                "Save one checked storyboard. Send validation_id from validate_plan OR resend its identical plan. A changed or stale plan needs new validation."
            );
        } else {
            tool["description"] = json!(
                "Validate your full EditPlan or compact storyboard with explicit picture trims and voice takes. Returns a validation_id for write_plan. Get exact sources and timing from authoring_guide."
            );
        }
    }
}

fn source<'a>(lib: &'a Library, id: &str) -> Option<&'a Media> {
    lib.by_id(id)
        .or_else(|| {
            let n = id
                .strip_prefix('m')?
                .parse::<usize>()
                .ok()?
                .checked_sub(1)?;
            lib.media.get(n)
        })
        .filter(|m| planner::editable(m))
}

fn target(brief: &Brief, strategy: Strategy) -> Target {
    let style = style_lib::starters();
    let active =
        (strategy == Strategy::StyleMatch && brief.strength > 0. && brief.series.is_none())
            .then(|| brief.style.as_ref().unwrap_or(&style[0]));
    Target {
        aspect: brief.aspect,
        duration_s: brief
            .duration_s
            .unwrap_or_else(|| strategy.target_seconds()),
        fps: 24.,
        loudness_lufs: brief.loudness_lufs,
        style_card: active.map(|c| c.id.to_string()),
        style_strength: active.map_or(0., |_| brief.strength),
        median_shot_s: active.map(|card| card.pacing.median_shot_s),
    }
}
pub(crate) fn guide(brief: &Brief, lib: &Library) -> Value {
    let media=lib.media.iter().enumerate().filter(|(_,m)|planner::editable(m)).map(|(n,m)|{
        json!({"alias":format!("m{}",n+1),"media_id":m.id,"name":m.name(),"type":m.bin,"duration_s":m.probe.duration,
            "audio":m.probe.channels>0,"picture":planner::playable(m),"flags":m.flags,
            "first_beat_s":m.audio.beats.first(),"description":m.description})
    }).collect::<Vec<_>>();
    let lines = if lib.lines.is_empty() {
        planner::script_from_footage(lib)
    } else {
        lib.lines.clone()
    };
    let speech = lines
        .iter()
        .map(|l| {
            json!({"line":l.number,"text":l.text,
        "takes":l.matches.iter().enumerate().filter_map(|(n,t)|{
            let m=source(lib,&t.media_id)?;
            let start=voice_start(t.start);
            Some(json!({"voice":format!("{}.{}",l.number,n+1),"media_id":m.id,"start_s":start,
                "min_duration_s":((t.end-start)*24.).ceil()/24.,"flags":m.flags}))
        }).collect::<Vec<_>>()})
        })
        .collect::<Vec<_>>();
    let targets = (0..brief.versions)
        .map(|i| {
            let strategy = if i == 0 && brief.template.is_some() {
                Strategy::Custom
            } else {
                planner::ALL[i % planner::ALL.len()]
            };
            json!({"id":format!("v{}",i+1),"strategy":strategy,"target":target(brief,strategy)})
        })
        .collect::<Vec<_>>();
    json!({"media":media,"speech":speech,"targets":targets,
        "timing":"Use seconds. Each picture starts immediately after the last, duration_s at least one frame. Use multiples of 1/24 s. Choose enough picture time for the entire voice take. Omit voice for silence. Graphics are beat-relative. Only source trims, recorded words and brief settings are expanded.",
        "compact":"plan = {id,strategy,rationale,beats:[{role,script_line?,voice?,pictures:[{media_id,in_s?,duration_s,punch_in?,transition_in?,reframe?}],motion_graphics?,sfx?}],flagged_lines:[{line,reason}],music?:{media_id,in_s,gain_db,beat_sync,duck_db},thumbnail_frames_s:[...]}. Use aliases for media_id. No suggestions or candidates have been chosen."})
}
fn voice_start(at: f64) -> f64 {
    ((at - 0.125).max(0.) * 24.).round() / 24.
}
fn clip(m: &Media, track: Track, start: f64, end: f64, offset: f64) -> Clip {
    Clip {
        media_id: m.id.clone(),
        track,
        in_s: start,
        out_s: end,
        offset_s: offset,
        speed: 1.,
        reframe: if m.bin == Bin::ScreenRecording {
            Reframe::FollowCursor
        } else {
            Reframe::TrackSubject
        },
        punch_in: 1.,
        transition_in: Transition::Cut,
        gain_db: 0.,
    }
}

impl Storyboard {
    fn expand(self, brief: &Brief, lib: &Library) -> Result<EditPlan> {
        let mut target = target(brief, self.strategy);
        let lines = if lib.lines.is_empty() {
            planner::script_from_footage(lib)
        } else {
            lib.lines.clone()
        };
        let mut beats = Vec::with_capacity(self.beats.len());
        for (i, scene) in self.beats.into_iter().enumerate() {
            let base = format!("beats[{i}]");
            let mut duration = 0.;
            let mut clips = Vec::new();
            let mut cues = vec![];
            for (j, shot) in scene.pictures.into_iter().enumerate() {
                let p = format!("{base}.pictures[{j}]");
                let m = source(lib, &shot.media_id)
                    .filter(|m| planner::playable(m))
                    .ok_or_else(|| {
                        PlanIssue::new(
                            format!("{p}.media_id"),
                            "picture_source",
                            "Select a picture source ID or alias from authoring_guide.",
                        )
                    })?;
                if shot.duration_s < 1. / target.fps - 1e-7
                    || shot.in_s < 0.
                    || (m.probe.fps > 0. && shot.in_s + shot.duration_s > m.probe.duration + 1e-5)
                {
                    return Err(PlanIssue::new(format!("{p}.duration_s"),"trim",
                        format!("Use at least one frame and keep the entire trim between 0 and {:.4} seconds.",m.probe.duration)).into());
                }
                let track = if m.bin == Bin::TalkingHead {
                    Track::ARoll
                } else {
                    Track::BRoll
                };
                let mut c = clip(m, track, shot.in_s, shot.in_s + shot.duration_s, duration);
                if let Some(value) = shot.transition_in {
                    c.transition_in = value;
                }
                if let Some(value) = shot.reframe {
                    c.reframe = value;
                }
                if let Some(value) = shot.punch_in {
                    c.punch_in = value;
                }
                duration += c.duration();
                clips.push(c);
            }
            if let Some(voice) = scene.voice {
                let (line,take)=lines.iter().find_map(|line|{
                    line.matches.iter().enumerate().find(|(n,_)|voice==format!("{}.{}",line.number,n+1)).map(|(_,t)|(line.number,t))
                }).filter(|(n,_)|Some(*n)==scene.script_line)
                .ok_or_else(||PlanIssue::new(format!("{base}.voice"),"take","Use a listed voice take for this script_line or omit voice for silence."))?;
                let m = source(lib, &take.media_id).ok_or_else(|| {
                    PlanIssue::new(
                        format!("{base}.voice"),
                        "source",
                        "Select an indexed voice take.",
                    )
                })?;
                let start = voice_start(take.start);
                if take.end - start > duration + 1e-6 {
                    return Err(PlanIssue::new(
                        format!("{base}.pictures"),
                        "speech_length",
                        format!(
                            "Allow at least {:.4} seconds of picture for line {line}.",
                            ((take.end - start) * 24.).ceil() / 24.
                        ),
                    )
                    .into());
                }
                let end = (take.end + 0.125)
                    .min(start + duration)
                    .min(m.probe.duration);
                clips.push(clip(m, Track::Voice, start, end, 0.));
                let words = m
                    .words
                    .iter()
                    .filter(|w| w.start >= take.start - 0.001 && w.end <= take.end + 0.001)
                    .collect::<Vec<_>>();
                for chunk in words.chunks(5) {
                    cues.push(Caption {
                        at_s: (chunk[0].start - start).max(0.),
                        end_s: (chunk.last().unwrap().end - start).min(duration),
                        text: chunk
                            .iter()
                            .map(|w| w.text.as_str())
                            .collect::<Vec<_>>()
                            .join(" "),
                    });
                }
            }
            beats.push(Beat {
                role: scene.role,
                script_line: if lib.lines.is_empty() {
                    None
                } else {
                    scene.script_line
                },
                duration_s: duration,
                clips,
                captions: !cues.is_empty(),
                cues,
                motion_graphics: scene.motion_graphics,
                sfx: scene.sfx,
            });
        }
        let mut music = self.music;
        if let Some(bed) = &mut music
            && let Some(m) = source(lib, &bed.media_id)
        {
            bed.media_id = m.id.clone();
        }
        // Compact timing is defined by the trims. An explicit target in the
        // user's brief remains binding. Otherwise strategies provide guidance.
        if brief.duration_s.is_none() && self.strategy != Strategy::Teaser15s {
            target.duration_s = beats.iter().map(|b| b.duration_s).sum();
        }
        Ok(EditPlan {
            id: self.id,
            strategy: self.strategy,
            rationale: self.rationale,
            target,
            beats,
            flagged_lines: self.flagged_lines,
            music,
            thumbnail_frames_s: self.thumbnail_frames_s,
        })
    }
}
pub(crate) fn decode(
    value: &Value,
    brief: &Brief,
    lib: &Library,
) -> Result<(EditPlan, &'static str)> {
    let (plan, notation) = if value.get("target").is_none()
        && value["beats"]
            .as_array()
            .is_some_and(|b| b.iter().any(|s| s.get("pictures").is_some()))
    {
        (
            PlanIssue::decode::<Storyboard>(value)?.expand(brief, lib)?,
            "compact",
        )
    } else {
        (PlanIssue::decode::<EditPlan>(value)?, "full")
    };
    plan.validate(lib)?;
    Ok((plan, notation))
}

impl Drafts {
    pub fn distinct(&self, plan: &EditPlan) -> Result<()> {
        if let Some(other) = self
            .saved
            .values()
            .find(|p| p.id != plan.id && planner::diversity(plan, p) <= planner::MIN_DIVERSITY)
        {
            return Err(PlanIssue::new("beats","distinct_versions",format!("The beat order and pictures are too close to {}. Change story order and select different picture sources. Rationale and duration alone do not count.",other.id)).into());
        }
        Ok(())
    }
}
