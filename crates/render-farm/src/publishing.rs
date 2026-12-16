use anyhow::{Result, ensure};
use media_brain::Library;
use planner::{Brief, EditPlan, Goal, Role};
use project::{Project, save_json};
use serde::{Deserialize, Serialize};
use std::{fmt::Write, fs, path::PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub start_s: f64,
    pub title: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Copy {
    pub title: String,
    pub description: String,
    pub hashtags: Vec<String>,
    pub chapters: Vec<Chapter>,
    pub platform: String,
}
fn short(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        return text;
    }
    let trimmed = planner::bounded_text(&text, limit - 1);
    format!(
        "{}…",
        trimmed.rsplit_once(' ').map_or(trimmed, |(head, _)| head)
    )
}
fn chapter_title(role: Role) -> &'static str {
    match role {
        Role::Hook => "Opening",
        Role::Setup => "Getting started",
        Role::Problem => "The challenge",
        Role::Solution => "The solution",
        Role::Demo => "How it works",
        Role::Proof => "The result",
        Role::Cta => "Next steps",
        Role::Outro => "Closing",
        Role::Other => "More details",
    }
}
impl Copy {
    pub fn from_plan(project: &Project, lib: &Library, plan: &EditPlan, brief: &Brief) -> Self {
        let chapters = plan
            .timeline()
            .map(|(start_s, beat)| {
                let line = beat
                    .script_line
                    .and_then(|n| lib.lines.iter().find(|l| l.number == n))
                    .map(|l| l.text.as_str());
                let title = line
                    .or_else(|| beat.cues.first().map(|c| c.text.as_str()))
                    .or_else(|| beat.motion_graphics.first().map(|g| g.text.as_str()))
                    .unwrap_or_else(|| chapter_title(beat.role));
                Chapter {
                    start_s,
                    title: short(title, 70),
                }
            })
            .collect::<Vec<_>>();
        let first_title = plan
            .beats
            .iter()
            .flat_map(|b| &b.motion_graphics)
            .find(|g| g.kind == planner::GraphicKind::Title)
            .map(|g| g.text.as_str())
            .unwrap_or_default();
        let title = [
            brief.title.as_str(),
            first_title,
            brief.look().intro.as_str(),
            &project.settings.name,
            "New story",
        ]
        .into_iter()
        .find(|s| !s.trim().is_empty())
        .unwrap();
        let tagline = match brief.goal {
            Goal::Explain => "How it works",
            Goal::Sell => "See it in action",
            Goal::Launch => "First look",
            Goal::Recap => "The highlights",
        };
        let mut content = vec![];
        for chapter in &chapters {
            if !content.contains(&chapter.title) {
                content.push(chapter.title.clone());
            }
        }
        let description = short(&content.join(" "), 480);
        let tag = |s: &str| {
            let clean = s
                .chars()
                .filter(|&c| media_brain::word_character(c))
                .collect::<String>();
            planner::bounded_text(&clean, 34).to_owned()
        };
        let mut hashtags = vec![];
        for topic in [title, brief.builtin.label(), tagline, brief.goal.label()] {
            let clean = tag(topic);
            let value = format!("#{clean}");
            if !clean.is_empty() && !hashtags.contains(&value) {
                hashtags.push(value);
            }
        }
        Self {
            title: short(&format!("{title} — {tagline}"), 90),
            description,
            hashtags,
            chapters,
            platform: brief.platform.label().into(),
        }
    }
    pub fn chapter_text(&self) -> String {
        let mut result = String::new();
        for chapter in &self.chapters {
            let total = chapter.start_s.floor() as usize;
            let clock = if total >= 3600 {
                format!(
                    "{:02}:{:02}:{:02}",
                    total / 3600,
                    total / 60 % 60,
                    total % 60
                )
            } else {
                format!("{:02}:{:02}", total / 60, total % 60)
            };
            writeln!(result, "{clock}  {}", chapter.title).unwrap();
        }
        result
    }
    /// The viewer's clipboard and the exported text file use the same copy.
    pub fn post(&self) -> String {
        format!(
            "{}\n\n{}\n\n{}\n\n{}",
            self.title,
            self.description,
            self.hashtags.join(" "),
            self.chapter_text()
        )
    }
    pub fn save(&self, project: &Project, version: &str) -> Result<PathBuf> {
        ensure!(
            (1..=10).any(|n| version == format!("v{n}")),
            "Choose a version for the publishing pack."
        );
        let dir = PathBuf::from("renders/final/publish").join(version);
        let root = project.scoped(&dir)?;
        fs::create_dir_all(&root)?;
        let chapters = self.chapter_text();
        let tags = self.hashtags.join(" ");
        let copy = self.post();
        for (filename, content) in [
            ("title.txt", &self.title),
            ("description.txt", &self.description),
            ("hashtags.txt", &tags),
            ("chapters.txt", &chapters),
            ("post.txt", &copy),
        ] {
            project::atomic_write(&root.join(filename), content.as_bytes())?;
        }
        save_json(&root.join("metadata.json"), self)?;
        Ok(dir.join("metadata.json"))
    }
}
