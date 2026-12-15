//! Alternate narration and translated captions for a locked cut.
//! Only the local UI can supply a recording. Agents may propose text.
use crate::{Output, Queue, Report, film, graphics, mix, record_outputs};
use anyhow::{Context, Result, ensure};
use media_brain::{Library, hash, probe};
use planner::{Brief, EditPlan};
use project::{Project, save_json};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Default)]
pub struct Recording {
    pub path: PathBuf,
    pub consent: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub recording: Option<Recording>,
    pub language: String,
    pub captions: Vec<String>,
}
pub fn valid_language(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let letters = |s: &str| s.chars().all(|c| c.is_ascii_alphabetic());
    parts
        .next()
        .is_some_and(|s| (2..=3).contains(&s.len()) && letters(s))
        && parts
            .next()
            .is_none_or(|s| (2..=4).contains(&s.len()) && letters(s))
        && parts.next().is_none()
}
pub fn replace_captions(plan: &mut EditPlan, lines: &[String]) -> Result<()> {
    let count = plan.cues().len();
    ensure!(
        count > 0
            && count == lines.len()
            && lines.iter().all(|s| !s.trim().is_empty()
                && s.chars().count() <= 240
                && !s.contains(['\0', '\n', '\r'])
                && !s.contains("-->")),
        "Enter one short translated line for each caption."
    );
    let cues = plan
        .beats
        .iter_mut()
        .filter(|b| b.captions)
        .flat_map(|b| b.cues.iter_mut());
    for (cue, text) in cues.zip(lines) {
        cue.text = text.trim().into();
    }
    Ok(())
}
impl Request {
    pub fn validate(&self, plan: &EditPlan) -> Result<()> {
        if let Some(voice) = &self.recording {
            ensure!(
                voice.consent,
                "Confirm this is your own voice before adding narration."
            );
            ensure!(
                media_brain::kind(&voice.path) == Some(media_brain::MediaKind::Audio)
                    && !voice.path.components().any(|s| matches!(
                        s.as_os_str()
                            .to_str()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .as_str(),
                        "style-ref" | "style-refs" | "style-references"
                    )),
                "Choose your own local audio recording."
            );
        }
        if !self.language.is_empty() {
            ensure!(
                cfg!(feature = "translations") && valid_language(&self.language),
                "Enable translations and use a language code such as es or pt-BR."
            );
            replace_captions(&mut plan.clone(), &self.captions)?;
        } else {
            ensure!(
                self.captions.is_empty() && self.recording.is_some(),
                "Choose your own narration recording."
            );
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
pub struct Edition {
    pub version: String,
    pub language: Option<String>,
    pub recording_sha256: Option<String>,
    pub outputs: Vec<Output>,
}

fn ingest(
    p: &Project,
    voice: &Recording,
    folder: &Path,
    duration: f64,
) -> Result<(PathBuf, String)> {
    ensure!(voice.consent, "Confirm that you own this recording.");
    let file = voice.path.canonicalize()?;
    ensure!(
        file.is_file()
            && !file.components().any(|c| matches!(
                c.as_os_str().to_str().unwrap_or("").to_lowercase().as_str(),
                "style-ref" | "style-refs" | "style-references"
            )),
        "Choose your own recording."
    );
    let info = probe(&file)?;
    ensure!(
        info.video_codec.is_none()
            && info.channels > 0
            && info.duration > 0.1
            && info.duration <= duration + 0.10,
        "Choose an audio recording that fits the length of this cut."
    );
    let key = hash(&file)?;
    let path = folder.join("narration.wav");
    let result = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ])
        .arg(&file)
        .args([
            "-vn",
            "-map_metadata",
            "-1",
            "-af",
            "apad",
            "-t",
            &duration.to_string(),
            "-ac",
            "1",
            "-ar",
            "48000",
            "-c:a",
            "pcm_s24le",
            "-n",
        ])
        .arg(&path)
        .output()?;
    ensure!(
        result.status.success() && media_brain::analyze_audio(&path, 1)?.lufs.is_some(),
        "This recording could not be read or was silent. Check its volume."
    );
    p.record("user","authorize_narration",serde_json::json!({"recording_sha256":key,"consent":true,"edition":folder.strip_prefix(&p.root)?}))?;
    Ok((path, key))
}

pub fn export(
    p: &Project,
    lib: &Library,
    plan: &EditPlan,
    request: &Request,
    queue: &Queue,
) -> Result<PathBuf> {
    request.validate(plan)?;
    ensure!(
        planner::Inputs::current(p, lib)?,
        "Refresh the storyboards before adding narration."
    );
    plan.validate(lib)?;
    let report: Report = serde_json::from_slice(&fs::read(p.scoped(Path::new("report.json"))?)?)?;
    let primary = report
        .pack
        .masters
        .iter()
        .find(|o| o.id == plan.id && !o.preview)
        .context("Export the approved movie first.")?;
    ensure!(
        crate::current(p, plan, primary) && planner::agent::read_plan(&p.root, &plan.id)? == *plan,
        "The cut changed. Export it again before adding narration."
    );
    let translated = !request.language.is_empty();
    let label = if translated {
        &request.language
    } else {
        "voice"
    };
    let dir = p.scoped(&Path::new("renders/final/editions").join(&plan.id))?;
    fs::create_dir_all(&dir)?;
    // Never overwrite a previous edition or an editor document.
    let pending = tempfile::Builder::new()
        .prefix(&format!("{label}-"))
        .tempdir_in(dir)?;
    let relative = pending.path().strip_prefix(&p.root)?;
    let mut variant = plan.clone();
    if translated {
        replace_captions(&mut variant, &request.captions)?;
    }
    queue.control.check()?;
    let narration = request
        .recording
        .as_ref()
        .map(|voice| ingest(p, voice, pending.path(), plan.duration()))
        .transpose()?;
    let bed = mix::build(p, lib, plan, queue)?;
    let mut outputs = vec![];
    let aspects = std::iter::once(plan.target.aspect).chain(
        [
            planner::Aspect::Wide,
            planner::Aspect::Portrait,
            planner::Aspect::Square,
        ]
        .into_iter()
        .filter(|a| report.pack.full && *a != plan.target.aspect),
    );
    let brief = Brief::load(p)?;
    for aspect in aspects {
        variant.target.aspect = aspect;
        let base = relative.join(format!("{}-{}", plan.id, aspect.slug()));
        let output = Output {
            id: plan.id.clone(),
            preview: false,
            movie: base.with_extension("mp4"),
            film: base.with_extension("fcproj"),
            srt: base.with_extension("srt"),
            plan: base.with_extension("json"),
        };
        let layers = graphics::build(p, &variant, false, queue)?;
        film::build(
            p,
            lib,
            &variant,
            &output,
            film::Sources {
                graphics: &layers,
                bed: bed.as_ref(),
                narration: narration.as_ref().map(|n| n.0.as_path()),
            },
            queue,
        )?;
        save_json(&p.root.join(&output.plan), &variant)?;
        save_json(
            &p.root.join(&output.plan).with_extension("brand.json"),
            brief.look(),
        )?;
        outputs.push(output);
    }
    let edition = Edition {
        version: plan.id.clone(),
        language: translated.then(|| label.to_owned()),
        recording_sha256: narration.map(|n| n.1),
        outputs,
    };
    save_json(&pending.path().join("edition.json"), &edition)?;
    let path = pending.keep();
    if let Some(key) = &edition.recording_sha256 {
        let assets = p.scoped(Path::new("assets.json"))?;
        let mut records: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&assets)?)?;
        records.push(serde_json::json!({"path":path.join("narration.wav").strip_prefix(&p.root)?,"source":"Creator's own local narration",
            "license":"Creator authorized this recording for this edition","source_sha256":key,"consent":true}));
        save_json(&assets, &records)?;
    }
    record_outputs(p)?;
    p.record("user","export_edition",serde_json::json!({"id":plan.id,"language":edition.language,"folder":path.strip_prefix(&p.root)?}))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_codes_cannot_supply_paths() {
        for s in ["pt-BR", "es", "zh-Hant", "fr"] {
            assert!(valid_language(s));
        }
        for s in ["", "/tmp", "a..", "../hi", "e", "en-us/hi", "en--GB", "en-"] {
            assert!(!valid_language(s));
        }
    }
}
