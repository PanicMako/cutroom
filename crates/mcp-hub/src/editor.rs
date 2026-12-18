//! Typed document edits for approved chat turns. No path, raw command or
//! bridge credential is accepted from the agent. The user can reject each edit.
use crate::{access::Access, tools::tool};
use anyhow::{Context, Result, ensure};
use craft_adapter::{App, Intent, Session};
use planner::{BrandKit, Grade};
use project::Project;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn operations(server: &str) -> Vec<Value> {
    let id = json!({"type":"integer","minimum":1});
    let db = json!({"type":"number","minimum":-60,"maximum":12});
    let text = json!({"type":"string","minLength":1,"maxLength":160});
    let position = json!({"type":"number","minimum":0,"maximum":16384});
    let layer = json!({"text":text,"x":position,"y":position,"size":{"type":"number","minimum":6,"maximum":512},"color":{"type":"string","pattern":"^#[0-9a-fA-F]{6}$"}});
    let mut operations = match server {
        "video" => vec![
            tool(
                "video.trim",
                "Adjust the in or out edge of a timeline clip by a signed number of frames. Inspect video.timeline first.",
                json!({"clip":id,"edge":{"enum":["in","out"],"type":"string"},"frames":{"type":"integer","minimum":-14400,"maximum":14400}}),
                &["clip", "edge", "frames"],
                false,
            ),
            tool(
                "video.move",
                "Move a timeline clip to an existing track at a time in seconds.",
                json!({"clip":id,"track":{"type":"string","pattern":"^[AV][1-9][0-9]?$"},"at_s":{"type":"number","minimum":0,"maximum":14400}}),
                &["clip", "track", "at_s"],
                false,
            ),
            tool(
                "video.transition",
                "Add a cross dissolve to the start of a picture clip.",
                json!({"clip":id,"frames":{"type":"integer","minimum":1,"maximum":240}}),
                &["clip", "frames"],
                false,
            ),
            tool(
                "video.level",
                "Set an audio clip gain in decibels.",
                json!({"clip":id,"db":db}),
                &["clip", "db"],
                false,
            ),
            tool(
                "video.color",
                "Apply a built-in color look to a picture clip. No external LUT paths.",
                json!({"clip":id,"look":{"type":"string","enum":["warm","cool","contrast"]}}),
                &["clip", "look"],
                false,
            ),
        ],
        "motion" => vec![tool(
            "motion.title",
            "Add an editable text layer to the active composition. Use composition pixels for x, y and size. For a timed overlay in a version, edit its plan instead.",
            layer,
            &["text", "x", "y", "size", "color"],
            false,
        )],
        "photo" => vec![tool(
            "photo.cover",
            "Add an editable headline to the active layered cover. Coordinates and size are canvas pixels.",
            layer,
            &["text", "x", "y", "size", "color"],
            false,
        )],
        "sound" => vec![tool(
            "sound.level",
            "Set the level of a mix track in decibels. Use a track id from sound.inspect.",
            json!({"track":id,"db":db}),
            &["track", "db"],
            false,
        )],
        _ => vec![],
    };
    for entry in &mut operations {
        entry["annotations"]["destructiveHint"] = json!(true);
        let description = entry["description"].as_str().unwrap();
        entry["description"] = json!(format!(
            "{description} Requires user approval. Live changes stay in the editor for review. Closed documents save with a backup."
        ));
    }
    operations
}

fn invalid(field: &str, correction: &str) -> anyhow::Error {
    crate::ToolIssue::new(field, "editor_value", correction).into()
}

enum Edit<'a> {
    Command(Intent<'a>, String),
    Look(u64, Grade),
}
impl<'a> Edit<'a> {
    fn parse(name: &str, args: &'a Value) -> Result<Self> {
        let identifier = |key: &str| {
            args[key].as_u64().filter(|n| *n > 0).ok_or_else(|| {
                invalid(
                    key,
                    "Use a positive ID returned by inspect or video.timeline.",
                )
            })
        };
        let number = |key: &str, lo: f64, hi: f64| {
            args[key]
                .as_f64()
                .filter(|n| (lo..=hi).contains(n))
                .ok_or_else(|| invalid(key, &format!("Use a number between {lo} and {hi}.")))
        };
        let value = |key: &str| {
            args[key]
                .as_str()
                .ok_or_else(|| invalid(key, "Use the documented text value."))
        };
        Ok(match name {
            "video.trim" => {
                let clip = identifier("clip")?;
                let edge = value("edge")?;
                if !matches!(edge, "in" | "out") {
                    return Err(invalid("edge", "Choose in or out."));
                }
                let frames = args["frames"]
                    .as_i64()
                    .filter(|n| *n != 0 && (-14400..=14400).contains(n))
                    .ok_or_else(|| {
                        invalid(
                            "frames",
                            "Use a nonzero signed frame count between −14400 and 14400.",
                        )
                    })?;
                let point = if edge == "in" { "start" } else { "end" };
                let direction = if frames > 0 { "later" } else { "earlier" };
                let count = frames.unsigned_abs();
                let unit = if count == 1 { "frame" } else { "frames" };
                Self::Command(
                    Intent::Trim {
                        clip,
                        from_start: edge == "in",
                        frames,
                    },
                    format!("Trim clip {clip} by moving its {point} {count} {unit} {direction}"),
                )
            }
            "video.move" => {
                let clip = identifier("clip")?;
                let track = value("track")?;
                if !(track.starts_with(['A', 'V'])
                    && (2..=3).contains(&track.len())
                    && track.as_bytes()[1] != b'0'
                    && track[1..].bytes().all(|b| b.is_ascii_digit()))
                {
                    return Err(invalid(
                        "track",
                        "Choose a track such as V1 or A1 from video.timeline.",
                    ));
                }
                let at = number("at_s", 0., 14400.)?;
                Self::Command(
                    Intent::Move { clip, track, at },
                    format!("Move clip {clip} to {track} at {at:.3} s"),
                )
            }
            "video.transition" => {
                let clip = identifier("clip")?;
                let frames = args["frames"]
                    .as_u64()
                    .filter(|n| (1..=240).contains(n))
                    .ok_or_else(|| {
                        invalid("frames", "Choose a transition of 1 to 240 whole frames.")
                    })? as u32;
                Self::Command(
                    Intent::Transition { clip, frames },
                    format!("Add a {frames}-frame dissolve to clip {clip}"),
                )
            }
            "video.level" => {
                let clip = identifier("clip")?;
                let db = number("db", -60., 12.)?;
                Self::Command(
                    Intent::Gain { clip, db },
                    format!("Set clip {clip} to {db:+.1} dB"),
                )
            }
            "sound.level" => {
                let track = identifier("track")?;
                let db = number("db", -60., 12.)?;
                Self::Command(
                    Intent::TrackGain { track, db },
                    format!("Set mix track {track} to {db:+.1} dB"),
                )
            }
            "video.color" => Self::Look(
                identifier("clip")?,
                match value("look")? {
                    "warm" => Grade::Warm,
                    "cool" => Grade::Cool,
                    "contrast" => Grade::Contrast,
                    _ => return Err(invalid("look", "Choose warm, cool or contrast.")),
                },
            ),
            "motion.title" | "photo.cover" => {
                let text = value("text")?;
                if text.trim().is_empty()
                    || text.chars().count() > 160
                    || text.chars().any(char::is_control)
                {
                    return Err(invalid("text", "Use one line of 1 to 160 characters."));
                }
                let color = value("color")?;
                if color.len() != 7
                    || !color.starts_with('#')
                    || !color[1..].bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err(invalid(
                        "color",
                        "Use # followed by six hexadecimal digits.",
                    ));
                }
                let x = number("x", 0., 16384.)?;
                let y = number("y", 0., 16384.)?;
                let size = number("size", 6., 512.)?;
                let font = "Arial";
                let intent = if name == "motion.title" {
                    Intent::Title {
                        text,
                        font,
                        x,
                        y,
                        size,
                        color,
                    }
                } else {
                    Intent::Brand {
                        text,
                        font,
                        x,
                        y,
                        size,
                        color,
                    }
                };
                Self::Command(
                    intent,
                    format!("Add “{text}” at ({x:.0}, {y:.0}) in {color}, {size:.0} px"),
                )
            }
            _ => return Err(invalid("operation", "Choose a listed editing tool.")),
        })
    }
    fn description(&self) -> String {
        match self {
            Self::Command(_, s) => s.clone(),
            Self::Look(clip, grade) => format!("Apply the {grade:?} look to clip {clip}"),
        }
    }
    fn apply(&self, session: &mut Session, project: &Project) -> Result<()> {
        match self {
            Self::Command(intent, _) => session.execute(*intent)?,
            Self::Look(clip, grade) => {
                let path = render_farm::grade::for_kit(
                    project,
                    &BrandKit {
                        grade: *grade,
                        ..Default::default()
                    },
                )?
                .context("Choose a color grade.")?;
                session.execute(Intent::Lut {
                    clip: *clip,
                    path: &path,
                })?
            }
        };
        Ok(())
    }
}

/// Bind a tool to one document. Observe both the on-disk file and the public
/// editor state before and after each user decision.
pub(crate) struct Document {
    path: PathBuf,
    digest: String,
    live: bool,
}
impl Document {
    pub fn bind(project: &Project, app: App, path: PathBuf, live: bool) -> Result<Self> {
        let relative = path.strip_prefix(&project.root)?;
        let (folder, extension) = match app {
            App::Video => ("film", "fcproj"),
            App::Motion => ("motion", "ecproj"),
            App::Photo => ("photo", "psd"),
            App::Sound => ("sound", "scraft"),
            _ => anyhow::bail!("This workspace is read only."),
        };
        ensure!(
            relative.starts_with(Path::new("craft").join(folder))
                && relative.extension().is_some_and(|v| v == extension)
                && project.scoped(relative)? == path
                && path.is_file(),
            "Choose a linked document inside this project."
        );
        Ok(Self {
            digest: media_brain::hash(&path)?,
            path,
            live,
        })
    }
    pub fn inspect(&self, project: &Project, session: &mut Session) -> Result<Value> {
        let info = session.execute(Intent::Inspect)?;
        let current = info["path"].as_str().map(Path::new);
        if current != Some(self.path.as_path())
            || project.scoped(self.path.strip_prefix(&project.root)?)? != self.path
            || media_brain::hash(&self.path)? != self.digest
        {
            return Err(crate::ToolIssue::new("document","changed","The linked document changed. Reopen the intended version and inspect it before making another edit.").into());
        }
        Ok(info)
    }
    pub fn edit(
        &self,
        project: &Project,
        session: &mut Session,
        access: &Access,
        name: &str,
        args: &Value,
    ) -> Result<Value> {
        let edit = Edit::parse(name, args)?;
        let before = self.inspect(project, session)?;
        let relative = self.path.strip_prefix(&project.root)?;
        let summary = edit.description();
        let mode = if self.live {
            "Review it in the open editor before saving."
        } else {
            "Save the document and keep a backup."
        };
        let file = self
            .path
            .file_name()
            .context("Choose a saved document.")?
            .to_string_lossy();
        access.confirm(format!("{summary} in {file}?\n{mode}"))?;
        if self.inspect(project, session)? != before {
            return Err(crate::ToolIssue::new("document","changed","The editor changed while waiting for permission. Inspect it again before retrying.").into());
        }
        access.wait()?;
        edit.apply(session, project)?;
        let mut previous = None;
        if !self.live {
            // Save beside the original to preserve relative media references.
            // The original is unchanged if the guest fails or the user stops.
            let suffix = self.path.extension().unwrap().to_str().unwrap();
            let target = tempfile::Builder::new()
                .prefix("agent-")
                .suffix(&format!(".{suffix}"))
                .tempfile_in(self.path.parent().unwrap())?
                .into_temp_path();
            // Sound refuses Save As to an existing file, even an empty one.
            // Release only our random placeholder. Keep TempPath cleanup on
            // every return and never request upstream overwrite permission.
            fs::remove_file(&target)?;
            session.execute(Intent::Save(&target))?;
            ensure!(
                target.symlink_metadata()?.is_file() && target.metadata()?.len() > 0,
                "The editor did not save the edited document."
            );
            access.wait()?;
            let folder = project.scoped(
                &Path::new("craft/history").join(uuid::Uuid::new_v4().simple().to_string()),
            )?;
            fs::create_dir_all(&folder)?;
            let backup = folder.join(self.path.file_name().unwrap());
            fs::copy(&self.path, &backup)?;
            ensure!(
                media_brain::hash(&backup)? == self.digest
                    && media_brain::hash(&project.scoped(relative)?)? == self.digest,
                "The saved document changed. Reopen and retry."
            );
            access.wait()?;
            target.persist(&self.path)?;
            previous = Some(backup);
        }
        let record = project.record(
            "agent",
            name,
            json!({
                "document":relative,"summary":summary,"live":self.live,"approved":true,
                "previous":previous.as_ref().and_then(|b|b.strip_prefix(&project.root).ok())
            }),
        );
        if record.is_err()
            && let Some(backup) = previous
        {
            project::atomic_write(&self.path, &fs::read(backup)?)?;
        }
        record?;
        Ok(
            json!({"applied":true,"saved":!self.live,"summary":summary,"next":if self.live{"The edit is open for review. Tell the user to save it in the editor."}else{"Reopen the version before the next document edit. Existing movies remain unchanged until published."}}),
        )
    }
}

/// Even read-only responses can contain absolute paths and embedded artwork.
pub(crate) fn scrub(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|k, _| {
                !matches!(
                    k.to_ascii_lowercase().as_str(),
                    "path" | "filepath" | "thumbnail" | "previewdata" | "pixels" | "waveform"
                )
            });
            for v in map.values_mut() {
                scrub(v);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(scrub),
        Value::String(s) if is_private_string(s) => *value = Value::Null,
        _ => {}
    }
}

fn is_private_string(s: &str) -> bool {
    let t = s.trim();
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("data:") || lower.starts_with("file://") {
        return true;
    }
    if t.starts_with('~') {
        return true;
    }
    if Path::new(t).is_absolute() {
        return true;
    }
    // Windows absolute/UNC paths on non-Windows hosts.
    let bytes = t.as_bytes();
    bytes.len() >= 3
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
        && bytes[0].is_ascii_alphabetic()
        || t.starts_with("\\\\")
        || t.starts_with("\\")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trim_approval_describes_the_requested_edge_count_and_direction() -> Result<()> {
        for (edge, frames, text) in [
            ("out", -1, "end 1 frame earlier"),
            ("out", 3, "end 3 frames later"),
            ("in", -2, "start 2 frames earlier"),
            ("in", 1, "start 1 frame later"),
        ] {
            let change = json!({"edge":edge, "clip":12, "frames":frames});
            let request = Edit::parse("video.trim", &change)?;
            assert_eq!(
                request.description(),
                format!("Trim clip 12 by moving its {text}")
            );
        }
        Ok(())
    }

    #[test]
    fn inspection_redacts_foreign_paths_and_artwork_on_every_host() {
        for private in [
            "/private/clip.mov",
            r"C:\Users\editor\clip.mov",
            "d:/footage/clip.mov",
            r"\projects\clip.mov",
            r"\\server\share\clip.mov",
            r"\\?\C:\clip.mov",
            "file:///home/editor/clip.mov",
            "FILE://server/share/clip.mov",
            "data:image/png;base64,AA==",
            "  DaTa:audio/wav;base64,AA==",
        ] {
            let mut data = json!({
                "assets": { "keep": "字幕" },
                "layers": [{ "file":private, "path":private, "name":"A: dialogue", "start":"00:04" }],
                "thumbnail": private,
                "note":"media/intro.mp4",
            });
            scrub(&mut data);
            assert_eq!(
                data,
                json!({
                    "assets": { "keep": "字幕" },
                    "layers": [{ "file":null, "name":"A: dialogue", "start":"00:04" }],
                    "note":"media/intro.mp4",
                })
            );
        }
    }

    #[test]
    fn unsafe_values_fail_before_approval() {
        for (name, body) in [
            ("video.trim", json!({"clip":1,"edge":"in","frames":0})),
            ("video.move", json!({"clip":1,"track":"V/../2","at_s":1.0})),
            ("video.transition", json!({"clip":0,"frames":10})),
            ("video.level", json!({"clip":3,"db":500})),
            ("sound.level", json!({"track":3,"db":-98})),
            ("video.color", json!({"clip":1,"look":"../../custom.cube"})),
            (
                "motion.title",
                json!({"text":"Title","x":1,"y":1,"color":"#fggggg","size":20}),
            ),
            (
                "photo.cover",
                json!({"text":"\n","x":1,"y":1,"color":"#ffffff","size":20}),
            ),
        ] {
            assert!(Edit::parse(name, &body).is_err(), "{name}");
        }
        let mut data = json!({"path":"hidden","layers":[{"thumbnail":"private","name":"Heading","file":"/private/clip.mov"}]});
        scrub(&mut data);
        assert_eq!(data, json!({"layers":[{"name":"Heading","file":null}]}));
    }
}
