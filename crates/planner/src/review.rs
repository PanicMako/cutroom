//! Non-linear editing on the project plans. Every revision has a complete
//! before/after pair. Undo history is scoped to one version, survives restart,
//! and refuses to overwrite a newer edit from a different review session.
use crate::{Beat, Clip, EditPlan, Gap, GapReason, Reframe, Strategy, Track, Transition, agent};
use anyhow::{Context, Result, bail, ensure};
use media_brain::{Bin, Library};
use project::{Project, save_json};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File},
    path::Path,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    #[serde(default)]
    pub id: u64,
    pub version: String,
    pub at_s: f64,
    pub text: String,
    pub resolved: bool,
    #[serde(default)]
    pub diff: Option<Diff>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diff {
    pub summary: String,
    pub changes: Vec<Change>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub field: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub plan: EditPlan,
    pub diff: Diff,
}

#[derive(Clone, Debug, Default)]
pub struct History {
    pub undo: Vec<Revision>,
    pub redo: Vec<Revision>,
}
#[derive(Clone, Debug)]
pub struct Revision {
    pub author: String,
    pub diff: Diff,
    pub before: EditPlan,
    pub after: EditPlan,
    pub comment: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Undo,
    Redo,
}

fn lock(project: &Project) -> Result<File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(project.scoped(Path::new("review.lock"))?)?;
    file.lock()?;
    Ok(file)
}
fn read(project: &Project, version: &str) -> Result<EditPlan> {
    project.scoped(Path::new(&format!("plans/{version}.json")))?;
    agent::read_plan(&project.root, version)
}
pub fn comments(project: &Project) -> Result<Vec<Comment>> {
    let path = project.scoped(Path::new("comments.json"))?;
    let mut result: Vec<Comment> = serde_json::from_slice(&fs::read(path)?)?;
    // Older projects used the one-based row number implicitly.
    for (i, comment) in result.iter_mut().enumerate() {
        if comment.id == 0 {
            comment.id = 1 + i as u64;
        }
        ensure!(
            comment.id == 1 + i as u64,
            "The review discussion is out of order. Restore its last saved version."
        );
    }
    Ok(result)
}
pub fn add_comment(
    project: &Project,
    actor: &str,
    version: &str,
    at_s: f64,
    text: &str,
) -> Result<Comment> {
    ReviewEdit::begin(project)?.add_comment(actor, version, at_s, text)
}
fn pending(project: &Project, id: u64) -> Result<(Comment, EditPlan)> {
    let note = comments(project)?
        .into_iter()
        .find(|n| n.id == id)
        .context("Choose an existing review comment.")?;
    ensure!(
        !note.resolved,
        "This comment is already resolved. Add another note for further changes."
    );
    let plan = read(project, &note.version)?;
    Ok((note, plan))
}
fn clip_label(clip: &Clip, lib: &Library) -> String {
    let name = lib.by_id(&clip.media_id).map_or("Source", |m| m.name());
    format!(
        "{name} · {:.2}–{:.2} s · {:.0}% · {:.2}× · {:+.1} dB · {:?}",
        clip.in_s,
        clip.out_s,
        clip.punch_in * 100.,
        clip.speed,
        clip.gain_db,
        clip.transition_in
    )
}
fn change(
    changes: &mut Vec<Change>,
    field: impl Into<String>,
    before: impl Into<String>,
    after: impl Into<String>,
) {
    let (before, after) = (before.into(), after.into());
    if before != after {
        changes.push(Change {
            field: field.into(),
            before,
            after,
        });
    }
}
fn beat_text(beat: &Beat) -> String {
    let line = beat
        .script_line
        .map_or(String::new(), |n| format!(" · line {n}"));
    format!("{:?}{line} · {:.2} s", beat.role, beat.duration_s)
}
pub fn diff(before: &EditPlan, after: &EditPlan, lib: &Library, summary: &str) -> Diff {
    let mut changes = Vec::new();
    let music = |p: &EditPlan| {
        p.music.as_ref().map_or_else(
            || "Off".into(),
            |m| {
                let name = lib.by_id(&m.media_id).map_or("Music", |s| s.name());
                format!(
                    "{name} · {:+.1} dB · duck {:+.1} dB · from {:.2} s",
                    m.gain_db, m.duck_db, m.in_s
                )
            },
        )
    };
    change(&mut changes, "Music", music(before), music(after));
    for i in 0..before.beats.len().max(after.beats.len()) {
        let label = format!("Beat {}", i + 1);
        let (a, b) = (before.beats.get(i), after.beats.get(i));
        if a == b {
            continue;
        }
        change(
            &mut changes,
            &label,
            a.map_or_else(|| "—".into(), beat_text),
            b.map_or_else(|| "—".into(), beat_text),
        );
        if let (Some(a), Some(b)) = (a, b) {
            let clips = |beat: &Beat| {
                beat.clips
                    .iter()
                    .map(|c| clip_label(c, lib))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let captions = |beat: &Beat| {
                if beat.captions {
                    beat.cues
                        .iter()
                        .map(|c| c.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                } else {
                    "Off".into()
                }
            };
            let graphics = |beat: &Beat| {
                beat.motion_graphics
                    .iter()
                    .map(|g| {
                        format!(
                            "{:?} · {} · {:.2}–{:.2} s",
                            g.kind,
                            g.text,
                            g.at_s,
                            g.at_s + g.duration_s
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            change(&mut changes, format!("{label} clips"), clips(a), clips(b));
            change(
                &mut changes,
                format!("{label} captions"),
                captions(a),
                captions(b),
            );
            change(
                &mut changes,
                format!("{label} graphics"),
                graphics(a),
                graphics(b),
            );
            if a.sfx != b.sfx {
                change(
                    &mut changes,
                    format!("{label} effects"),
                    format!("{:?}", a.sfx),
                    format!("{:?}", b.sfx),
                );
            }
        }
    }
    change(
        &mut changes,
        "Direction",
        &before.rationale,
        &after.rationale,
    );
    if changes.is_empty() && before != after {
        change(
            &mut changes,
            "Edit settings",
            "Previous revision",
            "Updated revision",
        );
    }
    Diff {
        summary: summary.trim().chars().take(240).collect(),
        changes,
    }
}

/// Replace a visual cutaway only. Source speech and caption timing remain intact.
fn alternate(lib: &Library, clip: &mut Clip) -> Result<()> {
    let span = clip.out_s - clip.in_s;
    let source = lib
        .media
        .iter()
        .filter(|m| {
            m.id != clip.media_id
                && crate::playable(m)
                && matches!(m.bin, Bin::BRoll | Bin::ScreenRecording | Bin::Photo)
                && (m.probe.fps == 0. || m.probe.duration >= span)
        })
        .min_by_key(|m| (m.flags.len(), m.bin != Bin::BRoll))
        .context("No other shot is long enough. Add another take and retry.")?;
    clip.media_id = source.id.clone();
    clip.in_s = 0.;
    clip.out_s = span;
    clip.track = Track::BRoll;
    clip.reframe = if source.bin == Bin::ScreenRecording {
        Reframe::FollowCursor
    } else {
        Reframe::TrackSubject
    };
    Ok(())
}

fn picture_at(beat: &Beat, local: f64) -> Result<usize> {
    beat.clips
        .iter()
        .position(|c| c.picture() && local >= c.offset_s - 1e-6 && local < c.end() - 1e-6)
        .or_else(|| beat.clips.iter().rposition(Clip::picture))
        .context("Choose a moment with a picture.")
}
fn faster(beat: &mut Beat, index: usize, fps: f64, lib: &Library) -> Result<()> {
    let clip = &mut beat.clips[index];
    let frames = (clip.duration() * fps).round() as usize;
    ensure!(
        frames >= 4,
        "That shot is too short to split. Choose a longer shot."
    );
    let split = (frames / 2) as f64 / fps;
    let mut next = clip.clone();
    next.in_s = clip.in_s + split * clip.speed;
    clip.out_s = next.in_s;
    next.offset_s += split;
    next.transition_in = Transition::Cut;
    if alternate(lib, &mut next).is_err() {
        next.punch_in = (next.punch_in * 1.18).min(8.);
    }
    beat.clips.insert(index + 1, next);
    Ok(())
}

pub fn propose(project: &Project, lib: &Library, comment: u64) -> Result<Proposal> {
    let (note, before) = pending(project, comment)?;
    let mut plan = before.clone();
    let text = note.text.to_lowercase();
    let has = |choices: &[&str]| choices.iter().any(|word| text.contains(word));
    let at = plan
        .beat_at(note.at_s)
        .context("This moment moved. Add a new comment at the playhead.")?;
    let local = note.at_s - plan.beats[..at].iter().map(|b| b.duration_s).sum::<f64>();
    let beat = &mut plan.beats[at];
    let i = picture_at(beat, local)?;
    let summary = if has(&["music", "soundtrack", "score"])
        && has(&[
            "louder", "up", "raise", "quieter", "lower", "down", "softer",
        ]) {
        let track = plan
            .music
            .as_mut()
            .context("There is no music bed. Add a soundtrack first.")?;
        let delta = if has(&["quieter", "lower", "down", "softer"]) {
            -3.
        } else {
            3.
        };
        track.gain_db = (track.gain_db + delta).clamp(-96., 12.);
        format!(
            "Adjusted the music to {:+.1} dB. Dialogue levels are unchanged.",
            track.gain_db
        )
    } else if has(&["faster", "quicker", "speed up", "tighter", "snappier"]) {
        faster(beat, i, plan.target.fps, lib)?;
        format!(
            "Added a cut in beat {} without changing the spoken line.",
            at + 1
        )
    } else if has(&[
        "take",
        "another shot",
        "different shot",
        "b-roll",
        "cutaway",
    ]) {
        alternate(lib, &mut beat.clips[i])?;
        format!(
            "Switched the shot in beat {} and kept the original dialogue.",
            at + 1
        )
    } else if has(&["zoom", "closer", "punch"]) {
        let clip = &mut beat.clips[i];
        clip.punch_in =
            (clip.punch_in * if has(&["out", "wider"]) { 0.9 } else { 1.15 }).clamp(1., 3.);
        format!(
            "Changed the crop in beat {} to {:.0}%.",
            at + 1,
            clip.punch_in * 100.
        )
    } else if has(&["caption", "subtitle"])
        && has(&["hide", "remove", "off", "show", "restore", "enable"])
    {
        beat.captions = !has(&["hide", "remove", "off"]);
        format!(
            "{} captions in beat {}.",
            if beat.captions { "Restored" } else { "Hid" },
            at + 1
        )
    } else if has(&["smooth", "dissolve", "soften"]) {
        beat.clips[i].transition_in = Transition::Dissolve;
        format!("Added a dissolve into the shot in beat {}.", at + 1)
    } else {
        bail!(
            "The local editor could not interpret that request. Try “faster here”, “another take” or “louder music”, or select an agent."
        );
    };
    plan.validate(lib)?;
    ensure!(
        before != plan,
        "That change is already applied. Try a different edit."
    );
    let diff = diff(&before, &plan, lib, &summary);
    Ok(Proposal { plan, diff })
}

/// Evidence of how a particular revision was created, recorded in the same
/// transaction as the before and after plans. A draft reference is local to
/// one MCP server and carries no credentials.
#[derive(Clone, Debug, Serialize)]
pub struct PlanEvidence {
    pub source: &'static str,
    pub index_read: bool,
    pub brief_read: bool,
    pub validated: bool,
    pub notation: &'static str,
}

struct Write<'a> {
    evidence: Option<&'a PlanEvidence>,
    actor: &'a str,
    action: &'a str,
    summary: &'a str,
    comment: Option<u64>,
}
fn save(
    project: &Project,
    lib: &Library,
    before: Option<&EditPlan>,
    after: &EditPlan,
    op: Write<'_>,
) -> Result<Diff> {
    after.validate(lib)?;
    let path = project.scoped(Path::new(&format!("plans/{}.json", after.id)))?;
    let diff = match before {
        Some(plan) => diff(plan, after, lib, op.summary),
        None => Diff {
            summary: op.summary.into(),
            changes: vec![],
        },
    };
    let mut detail =
        json!({"id":after.id,"before":before,"after":after,"diff":diff,"comment":op.comment});
    if let Some(evidence) = op.evidence {
        detail["planning"] = json!(evidence);
    }
    let notes = comments(project)?;
    let mut updated = notes.clone();
    if let Some(number) = op.comment {
        let note = updated
            .iter_mut()
            .find(|n| n.id == number && n.version == after.id)
            .context("The review comment was moved. Refresh the project.")?;
        note.resolved = op.action != "undo";
        note.diff = note.resolved.then(|| diff.clone());
    }
    let comments_path = project.scoped(Path::new("comments.json"))?;
    agent::write_plan(project, lib, after)?;
    let commit = || -> Result<()> {
        if updated != notes {
            save_json(&comments_path, &updated)?;
        }
        project.record(op.actor, op.action, detail)
    };
    if let Err(error) = commit() {
        if let Some(original) = before {
            save_json(&path, original)?;
        } else {
            fs::remove_file(&path)?;
        }
        if updated != notes {
            save_json(&comments_path, &notes)?;
        }
        return Err(error);
    }
    Ok(diff)
}

pub fn save_plan(
    project: &Project,
    lib: &Library,
    plan: &EditPlan,
    actor: &str,
    summary: &str,
) -> Result<Diff> {
    let _guard = lock(project)?;
    plan.validate(lib)?;
    let path = project.scoped(Path::new(&format!("plans/{}.json", plan.id)))?;
    let before = path.exists().then(|| read(project, &plan.id)).transpose()?;
    save(
        project,
        lib,
        before.as_ref(),
        plan,
        Write {
            evidence: None,
            actor,
            action: "write_plan",
            summary,
            comment: None,
        },
    )
}

/// Check the validated base again under the review lock. An old validation
/// cannot silently replace a manual change made during an approval prompt.
pub fn save_agent_plan(
    project: &Project,
    lib: &Library,
    plan: &EditPlan,
    base: Option<&EditPlan>,
    evidence: &PlanEvidence,
) -> Result<Diff> {
    let _guard = lock(project)?;
    plan.validate(lib)?;
    let path = project.scoped(Path::new(&format!("plans/{}.json", plan.id)))?;
    let before = path.exists().then(|| read(project, &plan.id)).transpose()?;
    if before.as_ref() != base {
        return Err(crate::PlanIssue::new(
            "id",
            "stale_base",
            "The saved version changed. Read it again and validate a new plan.",
        )
        .into());
    }
    save(
        project,
        lib,
        base,
        plan,
        Write {
            actor: "agent",
            action: "write_plan",
            evidence: Some(evidence),
            summary: if evidence.source == "prepare_versions" {
                "Saved a prepared storyboard"
            } else {
                "Saved the validated storyboard"
            },
            comment: None,
        },
    )
}

/// A direct manipulation may have been in progress while an agent saved
/// another revision. Check its base under the same lock as the write.
pub fn revise(
    project: &Project,
    lib: &Library,
    base: &EditPlan,
    edited: &EditPlan,
    summary: &str,
) -> Result<Diff> {
    let _guard = lock(project)?;
    ensure!(
        edited.id == base.id && edited != base && read(project, &base.id)? == *base,
        "The saved cut changed. Reopen it before applying your changes."
    );
    save(
        project,
        lib,
        Some(base),
        edited,
        Write {
            evidence: None,
            actor: "user",
            action: "write_plan",
            summary,
            comment: None,
        },
    )
}

pub fn resolve(
    project: &Project,
    lib: &Library,
    id: u64,
    proposal: &EditPlan,
    summary: &str,
    actor: &str,
) -> Result<Diff> {
    ReviewEdit::begin(project)?.resolve(lib, id, proposal, summary, actor)
}

pub fn history(project: &Project, version: &str) -> Result<History> {
    let mut stack = History::default();
    for item in project.history()? {
        let detail = &item["detail"];
        if detail["id"] != version {
            continue;
        }
        match item["action"].as_str() {
            Some("undo") => {
                if let Some(edit) = stack.undo.pop() {
                    stack.redo.push(edit);
                }
            }
            Some("redo") => {
                if let Some(edit) = stack.redo.pop() {
                    stack.undo.push(edit);
                }
            }
            Some("write_plan" | "resolve_comment" | "mix_versions")
                if detail["before"].is_object() && detail["before"] != detail["after"] =>
            {
                let revision = Revision {
                    author: item["actor"].as_str().unwrap_or("editor").into(),
                    diff: if detail["diff"].is_null() {
                        Diff {
                            summary: "Updated the storyboard".into(),
                            changes: vec![],
                        }
                    } else {
                        serde_json::from_value(detail["diff"].clone())?
                    },
                    before: serde_json::from_value(detail["before"].clone())?,
                    after: serde_json::from_value(detail["after"].clone())?,
                    comment: detail["comment"].as_u64(),
                };
                stack.undo.push(revision);
                stack.redo.clear();
            }
            _ => {}
        }
    }
    Ok(stack)
}

pub fn restore(
    project: &Project,
    lib: &Library,
    version: &str,
    direction: Direction,
    actor: &str,
) -> Result<EditPlan> {
    ReviewEdit::begin(project)?.restore(lib, version, direction, actor)
}

pub fn refresh_coverage(plan: &mut EditPlan, lib: &Library) {
    plan.flagged_lines = lib
        .lines
        .iter()
        .filter_map(|line| {
            let reason = if line.matches.is_empty() {
                GapReason::MissingFootage
            } else if !plan
                .beats
                .iter()
                .any(|b| b.script_line == Some(line.number))
            {
                GapReason::UserSkipped
            } else {
                return None;
            };
            Some(Gap {
                line: line.number,
                reason,
            })
        })
        .collect();
    let seconds = plan.duration();
    plan.target.duration_s = seconds;
    plan.thumbnail_frames_s = vec![seconds * 0.06, seconds * 0.44, seconds * 0.82];
}

/// Copy exact beat decisions including their local dialogue, cues, graphics
/// and effects. Keep the middle version's bed over the new cut.
pub fn mix(
    lib: &Library,
    version: &str,
    hook: &EditPlan,
    middle: &EditPlan,
    ending: &EditPlan,
) -> Result<EditPlan> {
    ensure!(
        middle.beats.len() >= 3,
        "Choose a middle with at least three beats."
    );
    let mut mixed = middle.clone();
    mixed.id = version.into();
    mixed.strategy = Strategy::Custom;
    mixed.rationale = format!(
        "Opening from {}, middle from {}, ending from {}.",
        hook.id, middle.id, ending.id
    );
    mixed.beats[0] = hook.beats.first().context("Choose an opening.")?.clone();
    *mixed.beats.last_mut().unwrap() = ending.beats.last().context("Choose an ending.")?.clone();
    // A hand-picked structure no longer promises a reference's median.
    mixed.target.style_strength = 0.;
    refresh_coverage(&mut mixed, lib);
    mixed.validate(lib)?;
    Ok(mixed)
}

pub fn mix_versions(
    project: &Project,
    lib: &Library,
    version: &str,
    sources: [&str; 3],
    actor: &str,
) -> Result<Proposal> {
    ReviewEdit::begin(project)?.mix_versions(lib, version, sources, actor)
}

/// A single review operation. Never hold a file lock while the user considers
/// an edit. Recheck all referenced cuts, the discussion and the append-only
/// history under the lock that will also protect the write.
pub struct ReviewEdit<'p> {
    project: &'p Project,
    _guard: File,
}
impl<'p> ReviewEdit<'p> {
    pub fn begin(project: &'p Project) -> Result<Self> {
        Ok(Self {
            project,
            _guard: lock(project)?,
        })
    }

    pub fn confirmed(
        project: &'p Project,
        versions: &[&str],
        confirm: impl FnOnce(&[EditPlan]) -> Result<()>,
    ) -> Result<Self> {
        let capture = || -> Result<_> {
            let plans = versions
                .iter()
                .map(|version| read(project, version))
                .collect::<Result<Vec<_>>>()?;
            let offset = project
                .scoped(Path::new("history.jsonl"))?
                .metadata()?
                .len();
            Ok((plans, comments(project)?, offset))
        };
        let original = {
            let _guard = lock(project)?;
            capture()?
        };
        confirm(&original.0)?;
        let edit = Self::begin(project)?;
        if original != capture()? {
            return Err(crate::PlanIssue::new(
                "id",
                "stale_base",
                "The cut or review history changed during approval. Read the latest edit and ask again.",
            ).into());
        }
        Ok(edit)
    }
    pub fn add_comment(self, actor: &str, version: &str, at_s: f64, text: &str) -> Result<Comment> {
        let project = self.project;
        let plan = read(project, version)?;
        ensure!(
            (0.0..plan.duration()).contains(&at_s),
            "Choose a moment inside the edit."
        );
        let text = text.trim();
        ensure!(
            !text.is_empty() && text.chars().count() <= 2000,
            "Enter a comment of up to 2,000 characters."
        );
        let mut items = comments(project)?;
        let note = Comment {
            id: items.len() as u64 + 1,
            version: version.into(),
            at_s,
            text: text.into(),
            resolved: false,
            diff: None,
        };
        items.push(note.clone());
        let path = project.scoped(Path::new("comments.json"))?;
        save_json(&path, &items)?;
        if let Err(error) = project.record(actor, "add_comment", json!(note)) {
            items.pop();
            save_json(&path, &items)?;
            return Err(error);
        }
        Ok(note)
    }

    pub fn resolve(
        self,
        lib: &Library,
        id: u64,
        proposal: &EditPlan,
        summary: &str,
        actor: &str,
    ) -> Result<Diff> {
        let project = self.project;
        let (note, before) = pending(project, id)?;
        let index = before
            .beat_at(note.at_s)
            .context("This moment moved. Add a new comment at the playhead.")?;
        ensure!(
            !summary.trim().is_empty() && summary.chars().count() <= 240,
            "Briefly describe the edit."
        );
        ensure!(
            before.id == proposal.id
                && before.target == proposal.target
                && before.strategy == proposal.strategy
                && before.beats.len() == proposal.beats.len()
                && before
                    .beats
                    .iter()
                    .zip(&proposal.beats)
                    .enumerate()
                    .all(|(i, (a, b))| i == index || a == b)
                && (before.beats[index] != proposal.beats[index] || before.music != proposal.music),
            "The edit must address this moment or the mix. Refresh the storyboard and retry."
        );
        save(
            project,
            lib,
            Some(&before),
            proposal,
            Write {
                evidence: None,
                actor,
                action: "resolve_comment",
                summary,
                comment: Some(id),
            },
        )
    }

    pub fn restore(
        self,
        lib: &Library,
        version: &str,
        direction: Direction,
        actor: &str,
    ) -> Result<EditPlan> {
        let project = self.project;
        let stack = history(project, version)?;
        let (action, edits) = match direction {
            Direction::Undo => ("undo", stack.undo),
            Direction::Redo => ("redo", stack.redo),
        };
        let revision = edits
            .last()
            .context("There are no more edits in this direction.")?;
        let (current, desired) = match direction {
            Direction::Undo => (&revision.after, &revision.before),
            Direction::Redo => (&revision.before, &revision.after),
        };
        ensure!(
            read(project, version)? == *current,
            "The storyboard has changed since this revision. Reopen the project before editing."
        );
        save(
            project,
            lib,
            Some(current),
            desired,
            Write {
                evidence: None,
                actor,
                action,
                summary: &revision.diff.summary,
                comment: revision.comment,
            },
        )?;
        Ok(desired.clone())
    }

    pub fn mix_versions(
        self,
        lib: &Library,
        version: &str,
        sources: [&str; 3],
        actor: &str,
    ) -> Result<Proposal> {
        let project = self.project;
        let before = read(project, version)?;
        let [a, b, c] = sources;
        let plan = mix(
            lib,
            version,
            &read(project, a)?,
            &read(project, b)?,
            &read(project, c)?,
        )?;
        ensure!(
            plan.beats != before.beats || plan.music != before.music,
            "Choose different parts to make a new cut."
        );
        let diff = save(
            project,
            lib,
            Some(&before),
            &plan,
            Write {
                evidence: None,
                actor,
                action: "mix_versions",
                summary: &plan.rationale,
                comment: None,
            },
        )?;
        Ok(Proposal { plan, diff })
    }
}
