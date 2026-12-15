//! Online preference learning. Feedback is applied immediately to a numeric
//! card. No clips, file names, user comments or analytics rows are persisted.
use crate::{StyleCard, starters};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Taste {
    pub card: StyleCard,
    pub picks: u32,
    pub rejections: u32,
    pub comments: u32,
}
pub enum Feedback<'a> {
    Pick(&'a StyleCard),
    Reject(&'a StyleCard),
    Comment(&'a str),
}
impl Default for Taste {
    fn default() -> Self {
        let mut card = starters()[3].clone();
        card.name = "My style".into();
        card.source_count = 0;
        Self {
            card: card.identified().expect("built-in style"),
            picks: 0,
            rejections: 0,
            comments: 0,
        }
    }
}
impl Taste {
    pub fn load(folder: &Path) -> Result<Self> {
        let path = folder.join("taste.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        ensure!(
            path.metadata()?.len() <= 32768,
            "The taste profile is too large. Reset your preferences."
        );
        let t: Self = serde_json::from_slice(&fs::read(path)?)?;
        t.card.validate()?;
        Ok(t)
    }
    pub fn save(&self, folder: &Path) -> Result<()> {
        self.card.validate()?;
        fs::create_dir_all(folder)?;
        project::save_json(&folder.join("taste.json"), self)
    }
    pub fn learn(&mut self, feedback: Feedback<'_>) -> Result<()> {
        let mut c = self.card.clone();
        match feedback {
            Feedback::Pick(example) | Feedback::Reject(example) => {
                example.validate()?;
                let picked = matches!(feedback, Feedback::Pick(_));
                let step = if picked { 0.22 } else { -0.10 };
                let lerp = |x: f64, y: f64| x + (y - x) * step;
                c.pacing.median_shot_s = lerp(c.pacing.median_shot_s, example.pacing.median_shot_s);
                c.pacing.p90_shot_s = lerp(c.pacing.p90_shot_s, example.pacing.p90_shot_s);
                c.hook.first_cut_s = lerp(c.hook.first_cut_s, example.hook.first_cut_s).max(0.);
                c.captions.words_per_line =
                    lerp(c.captions.words_per_line, example.captions.words_per_line).clamp(1., 18.);
                c.camera.punch_in_rate_per_min = lerp(
                    c.camera.punch_in_rate_per_min,
                    example.camera.punch_in_rate_per_min,
                )
                .clamp(0., 60.);
                c.broll_cover_ratio =
                    lerp(c.broll_cover_ratio, example.broll_cover_ratio).clamp(0., 1.);
                c.audio.music_energy =
                    lerp(c.audio.music_energy, example.audio.music_energy).clamp(0., 1.);
                c.audio.music_ducking_db =
                    lerp(c.audio.music_ducking_db, example.audio.music_ducking_db).clamp(-60., 0.);
                c.length_s.typical =
                    lerp(c.length_s.typical, example.length_s.typical).clamp(1., 14400.);
                if picked {
                    c.hook.pattern = example.hook.pattern;
                    c.captions.case = example.captions.case;
                    c.captions.position = example.captions.position;
                    self.picks = self.picks.saturating_add(1);
                } else {
                    self.rejections = self.rejections.saturating_add(1);
                }
            }
            Feedback::Comment(text) => {
                let lower = text.to_lowercase();
                let has = |tokens: &[&str]| tokens.iter().any(|&s| lower.contains(s));
                if has(&["faster", "quicker", "tighter", "snappier"]) {
                    c.pacing.median_shot_s *= 0.88;
                }
                if has(&["slower", "slow down", "breathe"]) {
                    c.pacing.median_shot_s *= 1.12;
                }
                if has(&["cutaway", "b-roll", "other take"]) {
                    c.broll_cover_ratio = (c.broll_cover_ratio + 0.05).min(1.);
                }
                if has(&["zoom", "punch in", "closer"]) {
                    c.camera.punch_in_rate_per_min =
                        (c.camera.punch_in_rate_per_min + 0.75).min(60.);
                }
                if has(&["music", "score", "soundtrack"]) {
                    let delta = if has(&["louder", "raise", "up"]) {
                        0.06
                    } else if has(&["quieter", "softer", "down", "lower"]) {
                        -0.06
                    } else {
                        0.
                    };
                    c.audio.music_energy = (c.audio.music_energy + delta).clamp(0., 1.);
                }
                self.comments = self.comments.saturating_add(1);
            }
        }
        c.pacing.median_shot_s = c.pacing.median_shot_s.clamp(0.25, 30.);
        c.pacing.p90_shot_s = c.pacing.p90_shot_s.clamp(c.pacing.median_shot_s, 120.);
        c.pacing.cuts_per_min = 60. / c.pacing.median_shot_s;
        c.source_count = self
            .picks
            .saturating_add(self.rejections)
            .saturating_add(self.comments);
        self.card = c.identified()?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DropOff {
    pub at_s: f64,
    pub lost_fraction: f64,
}
/// Parse a creator-supplied two-column retention CSV. The source stays at its
/// original location. Support either fractions or percentages across the file.
pub fn drop_offs(csv: &str) -> Result<Vec<DropOff>> {
    ensure!(
        csv.len() <= 4 * 1024 * 1024,
        "Choose a smaller retention CSV."
    );
    let mut samples = Vec::new();
    let mut percent = false;
    for (n, row) in csv.lines().enumerate() {
        if row.trim().is_empty() {
            continue;
        }
        let mut cols = row.split(',').map(|s| s.trim().trim_matches('"'));
        let raw = cols.next().context("Add a seconds column.")?;
        let value = cols.next().context("Add a retention column.")?;
        let Ok(time) = raw.parse::<f64>() else {
            if n == 0 {
                percent = value.contains('%');
                continue;
            }
            anyhow::bail!("The time column must contain seconds.");
        };
        let rate = value
            .trim_end_matches('%')
            .parse::<f64>()
            .context("Check the retention percentages.")?;
        ensure!(
            time.is_finite()
                && time >= 0.
                && samples.last().is_none_or(|&(t, _)| t < time)
                && (0.0..=100.).contains(&rate),
            "Check time order and retention percentages."
        );
        percent |= rate > 1. || value.ends_with('%');
        samples.push((time, rate));
    }
    ensure!(
        samples.len() >= 2,
        "Add at least two retention measurements."
    );
    let mut drops = samples
        .windows(2)
        .filter_map(|row| {
            let lost = (row[0].1 - row[1].1) / if percent { 100. } else { 1. };
            (lost >= 0.05 - 1e-9).then_some(DropOff {
                at_s: row[1].0,
                lost_fraction: lost,
            })
        })
        .collect::<Vec<_>>();
    drops.sort_by(|a, b| b.lost_fraction.total_cmp(&a.lost_fraction));
    drops.truncate(10);
    Ok(drops)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_move_toward_picks_and_away_from_rejections_without_notes() -> Result<()> {
        let mut taste = Taste::default();
        let original = taste.card.pacing.median_shot_s;
        let slow = &starters()[1];
        taste.learn(Feedback::Pick(slow))?;
        let picked = taste.card.pacing.median_shot_s;
        assert!(picked > original);
        taste.learn(Feedback::Reject(slow))?;
        assert!(taste.card.pacing.median_shot_s < picked);
        let before = taste.card.pacing.median_shot_s;
        taste.learn(Feedback::Comment("Faster here! private dialogue"))?;
        assert!(taste.card.pacing.median_shot_s < before);
        let tmp = tempfile::tempdir()?;
        taste.save(tmp.path())?;
        assert_eq!(Taste::load(tmp.path())?, taste);
        assert!(!fs::read_to_string(tmp.path().join("taste.json"))?.contains("private"));
        for _ in 0..100 {
            taste.learn(Feedback::Reject(slow))?;
        }
        taste.card.validate()
    }
    #[test]
    fn retention_import_sorts_significant_losses() -> Result<()> {
        let drops = drop_offs("seconds,retention\n0,100%\n2,94%\n3,72%\n4,71%")?;
        assert_eq!(drops.len(), 2);
        assert_eq!(
            drops[0],
            DropOff {
                at_s: 3.,
                lost_fraction: 0.22
            }
        );
        assert!(drop_offs("0,1\n0,0").is_err());
        assert!(drop_offs("0,1\n2,NaN").is_err());
        Ok(())
    }
}
