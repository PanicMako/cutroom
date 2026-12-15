use crate::*;
use anyhow::{Result, ensure};
use media_brain::{Bin, Library, Line, Match, Media};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use style_lib::{HookPattern, StyleCard};

#[derive(Default, Debug, Copy, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MissingShot {
    #[default]
    Graphic,
    Skip,
    Shoot,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Brief {
    pub versions: usize,
    pub duration_s: Option<f64>,
    pub aspect: Aspect,
    pub loudness_lufs: f64,
    pub style: Option<StyleCard>,
    pub strength: f64,
    pub missing: MissingShot,
    pub hook_line: Option<usize>,
    pub beat_sync: bool,
    pub title: String,
}
impl Default for Brief {
    fn default() -> Self {
        Self {
            versions: 5,
            duration_s: None,
            aspect: Aspect::Wide,
            loudness_lufs: -14.,
            style: None,
            strength: 1.,
            missing: MissingShot::Graphic,
            hook_line: None,
            beat_sync: true,
            title: String::new(),
        }
    }
}

/// Group utterances by natural pauses and sentence boundaries. Keep the original
/// recording time, including for repeated words within the same take.
pub fn script_from_footage(library: &Library) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut seen = HashSet::new();
    let mut takes = library
        .media
        .iter()
        .filter(|m| editable(m) && !m.words.is_empty())
        .collect::<Vec<_>>();
    takes.sort_by_key(|m| m.flags.len());
    for media in takes {
        let mut start = 0;
        for (i, word) in media.words.iter().enumerate() {
            if !word.text.ends_with(['.', '?', '!'])
                && i - start < 11
                && media
                    .words
                    .get(i + 1)
                    .is_some_and(|w| w.start - word.end < 0.6)
            {
                continue;
            }
            let text = media.words[start..=i]
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if seen.insert(text.to_lowercase()) {
                lines.push(Line {
                    number: lines.len() + 1,
                    text,
                    matches: vec![Match {
                        media_id: media.id.clone(),
                        start: media.words[start].start,
                        end: word.end,
                        confidence: 1.,
                    }],
                });
            }
            start = i + 1;
        }
    }
    lines
}

fn rationale(strategy: Strategy) -> &'static str {
    match strategy {
        Strategy::HookFirstFast => {
            "Open on the payoff and cut between the presenter and quick details before the ask."
        }
        Strategy::StoryArc => {
            "Let the presenter set the scene, build the story in order and close on the invitation."
        }
        Strategy::ProblemSolutionDemo => {
            "Name the problem, show the solution in use and give the demonstration room to breathe."
        }
        Strategy::Teaser15s => {
            "Start with the reveal and show the essential steps in a short invitation."
        }
        Strategy::StyleMatch => {
            "Let the style card set the opening, cut rhythm and sound of the edit."
        }
        Strategy::Custom => "Arrange the chosen moments in a custom sequence.",
    }
}
#[derive(Clone, Copy)]
struct Moment<'a> {
    line: Option<&'a Line>,
    role: Role,
}
impl Moment<'_> {
    fn take(&self) -> Option<&Match> {
        self.line.and_then(|line| line.matches.first())
    }
    fn text(&self) -> &str {
        self.line.map_or("", |line| &line.text)
    }
}

fn storyboard<'a>(
    lines: &'a [Line],
    strategy: Strategy,
    brief: &Brief,
    pass: usize,
    pictures: usize,
) -> Vec<Moment<'a>> {
    use Role::*;
    let mut order: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            !l.matches.is_empty()
                || brief.missing == MissingShot::Graphic && strategy != Strategy::Teaser15s
        })
        .map(|(i, l)| {
            let role = if lines.len() > 1 && i + 1 == lines.len() {
                Cta
            } else if l.text.ends_with('?') {
                Problem
            } else if i == 0 {
                Setup
            } else if i == 1 {
                Solution
            } else if i == lines.len().saturating_sub(2) {
                Proof
            } else {
                Demo
            };
            Moment {
                line: Some(l),
                role,
            }
        })
        .collect();
    if order.is_empty() {
        order = (0..pictures.clamp(1, 6))
            .map(|i| Moment {
                line: None,
                role: [Setup, Problem, Solution, Demo, Proof, Outro][i],
            })
            .collect();
    }
    let front = |order: &mut Vec<Moment<'a>>, role| {
        if let Some(i) = order
            .iter()
            .position(|b| b.role == role && b.line.is_none_or(|l| !l.matches.is_empty()))
        {
            let beat = order.remove(i);
            order.insert(0, beat);
        }
    };
    match strategy {
        Strategy::HookFirstFast => {
            front(&mut order, Proof);
            order[0].role = Hook;
        }
        Strategy::StoryArc => order[0].role = Setup,
        Strategy::ProblemSolutionDemo => {
            // Keep proof adjacent to the demonstration before optional graphics.
            order.sort_by_key(|m| match m.role {
                Problem => 0,
                Solution => 1,
                Demo if m.take().is_some() => 2,
                Proof => 3,
                Cta | Outro => 5,
                _ => 4,
            });
        }
        Strategy::Teaser15s => {
            if order.len() > 4 {
                let last = order.pop().unwrap();
                order.truncate(3);
                order.push(last);
            }
            front(&mut order, Solution);
            order[0].role = Hook;
        }
        Strategy::StyleMatch => {
            let role = match brief.style.as_ref().map(|s| s.hook.pattern) {
                Some(HookPattern::Question) => Problem,
                Some(HookPattern::BoldClaim) => Solution,
                _ => Demo,
            };
            front(&mut order, role);
            order[0].role = Hook;
        }
        Strategy::Custom => {}
    }
    if pass > 0 && order.len() > 2 {
        let end = order.len() - 1;
        order[..end].rotate_left(1);
        order[0].role = Hook;
    }
    if let Some(i) = order
        .iter()
        .position(|b| brief.hook_line.is_some() && b.line.map(|l| l.number) == brief.hook_line)
    {
        let mut hook = order.remove(i);
        hook.role = Hook;
        order.insert(0, hook);
    }
    order
}
const FPS: f64 = 24.;
fn seconds(frames: usize) -> f64 {
    frames as f64 / FPS
}
fn frames(s: f64) -> usize {
    (s * FPS).round() as usize
}
fn allocate(order: &mut Vec<Moment<'_>>, total: usize, grid: usize) -> Vec<usize> {
    // Reserve every spoken word before distributing breathing space. Omitted
    // lines are always returned as explicit gaps by the caller.
    let reserve = |m: &Moment<'_>| {
        m.take()
            .map_or(1, |t| ((t.end - t.start + 0.16) * FPS).ceil() as usize)
    };
    let mut required = 0;
    order.retain(|m| {
        let n = reserve(m);
        if required + n > total {
            return false;
        }
        required += n;
        true
    });
    if order.is_empty() {
        order.push(Moment {
            line: None,
            role: Role::Hook,
        });
        required = 1;
    }
    let mut remain = total;
    let mut lengths = vec![];
    for (i, m) in order.iter().enumerate() {
        let min = reserve(m);
        required -= min;
        let ideal = remain / (order.len() - i);
        let n = if i + 1 == order.len() {
            remain
        } else {
            ((ideal + grid / 2) / grid * grid).clamp(min, remain - required)
        };
        lengths.push(n);
        remain -= n;
    }
    lengths
}
fn clip(m: &Media, track: Track, start: f64, offset: f64, duration: f64) -> Clip {
    Clip {
        media_id: m.id.clone(),
        track,
        in_s: start,
        out_s: start + duration,
        offset_s: offset,
        speed: 1.,
        reframe: match m.bin {
            Bin::TalkingHead => Reframe::TrackSubject,
            Bin::ScreenRecording => Reframe::FollowCursor,
            _ => Reframe::Center,
        },
        punch_in: 1.,
        transition_in: Transition::Cut,
        gain_db: 0.,
    }
}
struct Director<'a> {
    strategy: Strategy,
    version: usize,
    pictures: Vec<&'a Media>,
    library: &'a Library,
    style: Option<&'a StyleCard>,
    shot: usize,
    serial: usize,
    last: Option<&'a str>,
}
impl<'a> Director<'a> {
    fn choose(&self, m: Moment<'_>, piece: usize) -> &'a Media {
        use Bin::*;
        let preferred = match self.strategy {
            Strategy::HookFirstFast => [TalkingHead, BRoll, ScreenRecording][self.serial % 3],
            Strategy::StoryArc => match m.role {
                Role::Demo => ScreenRecording,
                Role::Proof => BRoll,
                _ => TalkingHead,
            },
            Strategy::ProblemSolutionDemo => match m.role {
                Role::Solution | Role::Demo | Role::Proof => ScreenRecording,
                Role::Cta => TalkingHead,
                _ => BRoll,
            },
            Strategy::Teaser15s => {
                if piece % 2 == 1 {
                    ScreenRecording
                } else {
                    BRoll
                }
            }
            Strategy::StyleMatch => {
                if self.serial.is_multiple_of(3) {
                    ScreenRecording
                } else if self.style.is_some_and(|s| s.broll_cover_ratio < 0.5) && piece == 0 {
                    TalkingHead
                } else {
                    BRoll
                }
            }
            Strategy::Custom => BRoll,
        };
        let n = self.pictures.len();
        let candidate = (self.serial + self.version) % n;
        (0..n)
            .map(|i| self.pictures[(candidate + i) % n])
            .min_by_key(|source| {
                let bad = source.flags.contains("shaky")
                    || source.flags.contains("near_duplicate")
                    || source.flags.contains("duplicate")
                    || source.flags.contains("out_of_focus");
                let unmatched =
                    source.bin == TalkingHead && m.take().is_none_or(|t| t.media_id != source.id);
                let repeat = Some(source.id.as_str()) == self.last;
                (bad, unmatched, repeat, source.bin != preferred)
            })
            .unwrap()
    }
    fn compose(&mut self, m: Moment<'_>, length: usize, index: usize, brief: &Brief) -> Beat {
        let duration = seconds(length);
        let mut b = Beat {
            role: m.role,
            script_line: m
                .line
                .map(|l| l.number)
                .filter(|_| !self.library.lines.is_empty()),
            duration_s: duration,
            clips: vec![],
            captions: true,
            cues: vec![],
            motion_graphics: vec![],
            sfx: vec![],
        };
        let mut voice_in = 0.;
        if let Some(t) = m.take()
            && let Some(source) = self.library.by_id(&t.media_id)
        {
            voice_in = seconds(frames((t.start - 0.125).max(0.)));
            let end = (t.end + 0.125)
                .min(source.probe.duration)
                .min(voice_in + duration);
            if end > voice_in {
                b.clips
                    .push(clip(source, Track::Voice, voice_in, 0., end - voice_in));
                let words: Vec<_> = source
                    .words
                    .iter()
                    .filter(|w| w.start >= t.start - 0.001 && w.end <= t.end + 0.001)
                    .collect();
                let group = self.style.map_or(6, |s| {
                    s.captions.words_per_line.round().clamp(2., 10.) as usize
                });
                for chunk in words.chunks(group) {
                    let at_s = (chunk[0].start - voice_in).max(0.);
                    let end_s = (chunk.last().unwrap().end - voice_in).min(duration);
                    let mut text = chunk
                        .iter()
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    if let Some(style) = self.style
                        && style.captions.case == style_lib::Case::Upper
                    {
                        text = text.to_uppercase();
                    }
                    if end_s > at_s {
                        b.cues.push(Caption { at_s, end_s, text });
                    }
                }
            }
        }
        let mut elapsed = 0;
        let mut piece = 0;
        while elapsed < length {
            let source = self.choose(m, piece);
            let available = if source.probe.fps == 0. {
                length
            } else {
                (source.probe.duration * FPS).floor() as usize
            };
            let remaining = length - elapsed;
            let ideal = if remaining * 3 < self.shot * 4 {
                remaining
            } else {
                self.shot
            };
            let mut count = ideal.min(remaining).min(available);
            let synced = m.take().is_some_and(|t| source.id == t.media_id);
            let mut start = if synced {
                voice_in + seconds(elapsed)
            } else if source.probe.fps > 0. {
                seconds((self.serial * 13 + self.version * 7) % (available - count + 1))
            } else {
                0.
            };
            if synced && start + seconds(count) > source.probe.duration {
                let left = ((source.probe.duration - start) * FPS).floor().max(0.) as usize;
                if left > 0 {
                    count = left;
                } else {
                    start = 0.;
                }
            }
            let mut picture = clip(
                source,
                if source.bin == Bin::TalkingHead {
                    Track::ARoll
                } else {
                    Track::BRoll
                },
                start,
                seconds(elapsed),
                seconds(count),
            );
            if self.serial > 0
                && piece == 0
                && (self.strategy == Strategy::StoryArc
                    || self.strategy == Strategy::ProblemSolutionDemo && index == 2)
            {
                picture.transition_in = Transition::Dissolve;
            }
            if self.strategy == Strategy::HookFirstFast && piece > 0
                || self
                    .style
                    .is_some_and(|s| s.camera.punch_in_rate_per_min >= 6. && self.serial % 4 == 1)
            {
                picture.punch_in = 1.08;
            }
            b.clips.push(picture);
            elapsed += count;
            piece += 1;
            self.serial += 1;
            self.last = Some(&source.id);
        }
        if index == 0
            || m.role == Role::Cta
            || m.line.is_some() && m.take().is_none()
            || m.role == Role::Solution
        {
            let missing = m.line.is_some() && m.take().is_none();
            let kind = if missing {
                GraphicKind::MissingShotCard
            } else if index == 0 {
                GraphicKind::Title
            } else if m.role == Role::Cta {
                GraphicKind::LogoSting
            } else {
                GraphicKind::LowerThird
            };
            let introduced = self.library.lines.iter().find_map(|l| {
                let mut words = l.text.split_whitespace();
                match words.next()?.to_ascii_lowercase().as_str() {
                    "meet" | "introducing" => words.next().map(|s| s.trim_matches([',', '.', '!'])),
                    _ => None,
                }
            });
            let text = if missing {
                m.text()
            } else if index == 0 && !brief.title.trim().is_empty() {
                brief.title.as_str()
            } else if kind == GraphicKind::LowerThird {
                m.text()
                    .split_once(',')
                    .map_or(m.text(), |(_, tail)| tail.trim().trim_end_matches('.'))
            } else {
                introduced.unwrap_or(m.text())
            };
            if !text.trim().is_empty() {
                b.motion_graphics.push(Graphic {
                    kind,
                    text: text.chars().take(200).collect(),
                    at_s: 0.,
                    duration_s: if missing { duration } else { duration.min(1.5) },
                });
            }
            if m.role == Role::Cta
                && let Some(logo) = self
                    .library
                    .media
                    .iter()
                    .find(|m| m.bin == Bin::Graphic && editable(m))
            {
                b.clips.push(clip(logo, Track::Overlay, 0., 0., duration));
            }
            b.sfx.push(Sfx {
                kind: if index == 0 {
                    SoundKind::Whoosh
                } else if m.role == Role::Cta {
                    SoundKind::Chime
                } else {
                    SoundKind::Click
                },
                at_s: 0.,
                gain_db: -15.,
            });
        }
        b
    }
}

pub fn plan_versions(library: &Library, brief: &Brief) -> Result<Vec<EditPlan>> {
    ensure!(
        (1..=10).contains(&brief.versions),
        "Choose between one and ten versions."
    );
    ensure!(
        brief.duration_s.is_none_or(|s| (0.1..=14400.).contains(&s))
            && (0.0..=1.).contains(&brief.strength),
        "Check the duration and style strength."
    );
    let pictures: Vec<_> = library
        .media
        .iter()
        .filter(|m| playable(m) && (m.probe.fps == 0. || m.probe.duration >= 1. / FPS))
        .collect();
    ensure!(
        !pictures.is_empty(),
        "Add a video or photo to build a storyboard."
    );
    let inferred;
    let lines = if library.lines.is_empty() {
        inferred = script_from_footage(library);
        &inferred
    } else {
        &library.lines
    };
    let track = library
        .media
        .iter()
        .find(|m| m.bin == Bin::Music && editable(m) && m.probe.duration > 0.);
    let interval = track.and_then(|t| {
        style_lib::median(
            &t.audio
                .beats
                .windows(2)
                .map(|w| w[1] - w[0])
                .collect::<Vec<_>>(),
        )
    });
    let sync = brief.beat_sync && interval.is_some();
    let grid = if sync {
        frames(interval.unwrap()).clamp(1, 48)
    } else {
        1
    };
    let starter = style_lib::starters();
    let card = brief.style.as_ref().unwrap_or(&starter[0]);
    card.validate()?;
    (0..brief.versions)
        .map(|i| {
            let strategy = ALL[i % ALL.len()];
            let total = frames(
                brief
                    .duration_s
                    .unwrap_or_else(|| strategy.target_seconds()),
            );
            let style = (strategy == Strategy::StyleMatch && brief.strength > 0.).then_some(card);
            let mut order = storyboard(lines, strategy, brief, i / ALL.len(), pictures.len());
            let lengths = allocate(&mut order, total, grid);
            let strength = if style.is_some() { brief.strength } else { 0. };
            let rate = match strategy {
                Strategy::HookFirstFast => 1.,
                Strategy::StoryArc => 4.,
                Strategy::ProblemSolutionDemo => 3.5,
                Strategy::Teaser15s => 1.5,
                Strategy::StyleMatch => {
                    2.5 * (1. - strength) + card.pacing.median_shot_s * strength
                }
                Strategy::Custom => 2.5,
            };
            let shot = if style.is_some() {
                frames(rate).clamp(3, total.max(3))
            } else {
                ((frames(rate) + grid / 2) / grid * grid).max(grid)
            };
            let mut director = Director {
                strategy,
                version: i,
                pictures: pictures.clone(),
                library,
                style,
                shot,
                serial: 0,
                last: None,
            };
            let beats: Vec<_> = order
                .iter()
                .zip(lengths)
                .enumerate()
                .map(|(i, (&moment, n))| director.compose(moment, n, i, brief))
                .collect();
            let flagged_lines = library
                .lines
                .iter()
                .filter_map(|line| {
                    let reason = if line.matches.is_empty() {
                        GapReason::MissingFootage
                    } else if beats.iter().any(|b| b.script_line == Some(line.number)) {
                        return None;
                    } else if strategy == Strategy::Teaser15s {
                        GapReason::ShortVersion
                    } else {
                        GapReason::InsufficientTime
                    };
                    Some(Gap {
                        line: line.number,
                        reason,
                    })
                })
                .collect();
            let duration_s = seconds(total);
            let plan = EditPlan {
                id: format!("v{}", i + 1),
                strategy,
                rationale: rationale(strategy).into(),
                target: Target {
                    duration_s,
                    fps: FPS,
                    aspect: brief.aspect,
                    loudness_lufs: brief.loudness_lufs,
                    style_card: style.map(|s| s.id.to_string()),
                    style_strength: strength,
                    median_shot_s: style.map(|s| s.pacing.median_shot_s),
                },
                beats,
                flagged_lines,
                music: track.map(|m| Music {
                    media_id: m.id.clone(),
                    in_s: if sync { m.audio.beats[0] } else { 0. },
                    gain_db: -10.,
                    beat_sync: sync,
                    duck_db: style.map_or(-12., |s| s.audio.music_ducking_db),
                }),
                thumbnail_frames_s: vec![duration_s * 0.06, duration_s * 0.44, duration_s * 0.82],
            };
            plan.validate(library)?;
            Ok(plan)
        })
        .collect()
}

// Compare the actual narrative and the source selection, ignoring version IDs,
// target length, wording and cosmetic differences.
pub const MIN_DIVERSITY: f64 = 0.30;
pub fn diversity(a: &EditPlan, b: &EditPlan) -> f64 {
    let mut row: Vec<_> = (0..=b.beats.len()).collect();
    for (i, x) in a.beats.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.beats.iter().enumerate() {
            let cost = usize::from((x.role, x.script_line) != (y.role, y.script_line));
            let next = (diagonal + cost).min(row[j] + 1).min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    let order = row[b.beats.len()] as f64 / a.beats.len().max(b.beats.len()).max(1) as f64;
    let shots = |plan: &EditPlan| {
        plan.beats
            .iter()
            .flat_map(|b| {
                b.clips
                    .iter()
                    .filter(|c| c.picture())
                    .map(|c| (b.script_line, c.media_id.clone()))
            })
            .collect::<HashSet<_>>()
    };
    let (x, y) = (shots(a), shots(b));
    let different = x.symmetric_difference(&y).count() as f64 / x.union(&y).count().max(1) as f64;
    0.5 * order + 0.5 * different
}
