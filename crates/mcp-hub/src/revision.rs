//! A chat agent can change an existing plan without reproducing its media
//! hashes, captions and floating-point timings. Operations have no side effects
//! until the entire result validates and the user approves the write.
use anyhow::Result;
use media_brain::Library;
use planner::{EditPlan, Graphic, GraphicKind, PlanIssue, Transition};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Revision {
    /// A version read with get_plan in this turn.
    pub id: String,
    /// Applied in order. All beat, clip and cue numbers are one-based.
    #[schemars(length(min = 1, max = 32))]
    changes: Vec<Change>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    /// Place text at an absolute timeline time in seconds. Keep it within a beat.
    AddGraphic {
        kind: GraphicKind,
        text: String,
        at_s: f64,
        duration_s: f64,
    },
    /// Choose another picture for a cut. Keep the cut's timing and other layers.
    ReplacePicture {
        beat: usize,
        clip: usize,
        media_id: String,
        in_s: f64,
    },
    /// Move an entire beat including all its synchronized layers to position to.
    MoveBeat {
        from: usize,
        to: usize,
    },
    Transition {
        beat: usize,
        clip: usize,
        transition: Transition,
    },
    Caption {
        beat: usize,
        cue: usize,
        text: String,
    },
    MusicLevel {
        gain_db: f64,
    },
    ClipLevel {
        beat: usize,
        clip: usize,
        gain_db: f64,
    },
}

pub(crate) fn extend(tool: &mut Value) {
    let mut revision = serde_json::to_value(schemars::schema_for!(Revision)).unwrap();
    let defs = revision.as_object_mut().unwrap().remove("$defs").unwrap();
    let schema = &mut tool["inputSchema"];
    schema["$defs"]
        .as_object_mut()
        .unwrap()
        .extend(defs.as_object().unwrap().clone());
    schema["properties"]["revision"] = revision;
    schema["required"] = json!([]);
    schema["oneOf"] = json!([{"required":["plan"]}, {"required":["revision"]}]);
    tool["description"] = json!(
        "Check an edited storyboard. For small changes read get_plan, then provide revision with one-based numbers and absolute times. Alternatively submit the complete plan. Save only with the returned validation_id."
    );
}

fn index(n: usize, len: usize, field: &str) -> Result<usize> {
    if n == 0 || n > len {
        return Err(PlanIssue::new(
            field,
            "item_number",
            if len == 0 {
                "This list is empty. Choose an existing item from get_plan.".to_owned()
            } else {
                format!("Use an item number from 1 through {len} in get_plan.")
            },
        )
        .into());
    }
    Ok(n - 1)
}

impl Revision {
    pub fn apply(self, base: &EditPlan, library: &Library) -> Result<EditPlan> {
        if !(1..=32).contains(&self.changes.len()) {
            return Err(
                PlanIssue::new("revision.changes", "count", "Send 1 to 32 changes.").into(),
            );
        }
        let mut plan = base.clone();
        for (number, edit) in self.changes.into_iter().enumerate() {
            let field = |key: &str| format!("revision.changes[{number}].{key}");
            let scene = |n| index(n, plan.beats.len(), &field("beat"));
            match edit {
                Change::AddGraphic {
                    kind,
                    text,
                    at_s,
                    duration_s,
                } => {
                    let beat = plan.beat_at(at_s).ok_or_else(|| {
                        PlanIssue::new(
                            field("at_s"),
                            "timeline_time",
                            format!(
                                "Place the graphic from 0 up to but excluding {:.3} seconds.",
                                plan.duration()
                            ),
                        )
                    })?;
                    let start: f64 = plan.beats[..beat].iter().map(|b| b.duration_s).sum();
                    plan.beats[beat].motion_graphics.push(Graphic {
                        kind,
                        text,
                        at_s: at_s - start,
                        duration_s,
                    });
                }
                Change::ReplacePicture {
                    beat,
                    clip,
                    media_id,
                    in_s,
                } => {
                    let i = scene(beat)?;
                    let j = index(clip, plan.beats[i].clips.len(), &field("clip"))?;
                    let c = &mut plan.beats[i].clips[j];
                    if !c.picture() {
                        return Err(PlanIssue::new(format!("beats[{i}].clips[{j}].track"), "picture", "Choose an A-roll or B-roll picture clip. Keep the voice on its original track.").into());
                    }
                    c.media_id = media_id;
                    c.out_s = in_s + (c.out_s - c.in_s);
                    c.in_s = in_s;
                }
                Change::MoveBeat { from, to } => {
                    let from = index(from, plan.beats.len(), &field("from"))?;
                    let to = index(to, plan.beats.len(), &field("to"))?;
                    let item = plan.beats.remove(from);
                    plan.beats.insert(to, item);
                }
                Change::Caption { beat, cue, text } => {
                    let i = scene(beat)?;
                    let j = index(cue, plan.beats[i].cues.len(), &field("cue"))?;
                    plan.beats[i].cues[j].text = text;
                }
                Change::Transition {
                    beat,
                    clip,
                    transition,
                } => {
                    let i = scene(beat)?;
                    let j = index(clip, plan.beats[i].clips.len(), &field("clip"))?;
                    let c = &mut plan.beats[i].clips[j];
                    if !c.picture() {
                        return Err(PlanIssue::new(
                            format!("beats[{i}].clips[{j}].track"),
                            "picture",
                            "Select a picture for the transition.",
                        )
                        .into());
                    }
                    c.transition_in = transition;
                }
                Change::MusicLevel { gain_db } => {
                    plan.music.as_mut().ok_or_else(||PlanIssue::new("music","missing_track","This version has no music. Choose a version with a music bed or add music in a full plan."))?.gain_db=gain_db;
                }
                Change::ClipLevel {
                    beat,
                    clip,
                    gain_db,
                } => {
                    let i = scene(beat)?;
                    let j = index(clip, plan.beats[i].clips.len(), &field("clip"))?;
                    plan.beats[i].clips[j].gain_db = gain_db;
                }
            }
        }
        if &plan == base {
            return Err(PlanIssue::new("revision.changes","unchanged","These changes leave the saved plan unchanged. Tell the user or choose a different change.").into());
        }
        plan.validate(library)?;
        Ok(plan)
    }
}
