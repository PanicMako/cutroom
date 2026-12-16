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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    pub hook: Option<Hook>,
    pub builtin: Builtin,
    pub platform: Platform,
    pub tone: Tone,
    pub audience: Audience,
    pub goal: Goal,
    pub brand: BrandKit,
    pub template: Option<Template>,
    pub series: Option<SeriesKit>,
    pub auto_duck: bool,
    pub screen_polish: bool,
    pub full_pack: bool,
    pub missing_lines: std::collections::BTreeMap<usize, MissingShot>,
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
            hook: None,
            builtin: Builtin::default(),
            platform: Platform::default(),
            tone: Tone::default(),
            audience: Audience::default(),
            goal: Goal::default(),
            brand: BrandKit::default(),
            template: None,
            series: None,
            auto_duck: true,
            screen_polish: true,
            full_pack: false,
            missing_lines: Default::default(),
        }
    }
}
impl Brief {
    /// Delivery formats can be chosen at export. Every other change must
    /// go through planning again before approving the storyboard.
    pub fn same_story(&self, planned: &Self) -> bool {
        if self.full_pack == planned.full_pack {
            return self == planned;
        }
        let mut draft = self.clone();
        draft.full_pack = planned.full_pack;
        &draft == planned
    }
    pub fn look(&self) -> &BrandKit {
        self.series.as_ref().map_or(&self.brand, |s| &s.brand)
    }
    pub fn set_platform(&mut self, platform: Platform) {
        self.platform = platform;
        self.loudness_lufs = platform.loudness().lufs();
        self.aspect = platform.aspect();
    }
    pub fn missing_choice(&self, line: usize) -> MissingShot {
        self.missing_lines
            .get(&line)
            .copied()
            .unwrap_or(self.missing)
    }
    pub fn load(project: &project::Project) -> Result<Self> {
        let path = project.scoped(std::path::Path::new("brief.json"))?;
        let brief: Self = if path.exists() {
            serde_json::from_slice(&std::fs::read(path)?)?
        } else {
            Self::default()
        };
        brief.look().validate()?;
        Ok(brief)
    }
    pub fn save(&self, project: &project::Project) -> Result<()> {
        self.look().save(project)?;
        project::save_json(&project.scoped(std::path::Path::new("brief.json"))?, self)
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
            if !word
                .text
                .ends_with(['.', '?', '!', '।', '॥', '؟', '。', '？', '！'])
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
                || brief.missing_choice(l.number) == MissingShot::Graphic
                    && strategy != Strategy::Teaser15s
        })
        .map(|(i, l)| {
            let role = if lines.len() > 1 && i + 1 == lines.len() {
                Cta
            } else if l.text.ends_with(['?', '؟', '？']) {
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
    if strategy != Strategy::StoryArc {
        match brief.goal {
            Goal::Explain => front(&mut order, Problem),
            Goal::Sell => front(&mut order, Proof),
            Goal::Recap => front(&mut order, Demo),
            Goal::Launch => {}
        }
    }
    if let Some(template) = brief
        .template
        .as_ref()
        .filter(|_| strategy == Strategy::Custom)
    {
        let mut used = HashSet::new();
        let source = order.clone();
        order = template
            .beats
            .iter()
            .map(|beat| {
                let pick = source
                    .iter()
                    .find(|m| {
                        m.line.is_some_and(|l| Some(l.number) == beat.line) && beat.line.is_some()
                    })
                    .or_else(|| {
                        source.iter().find(|m| {
                            m.role == beat.role && m.line.is_some_and(|l| !used.contains(&l.number))
                        })
                    })
                    .or_else(|| {
                        source
                            .iter()
                            .find(|m| m.line.is_some_and(|l| !used.contains(&l.number)))
                    });
                let line = pick.and_then(|m| m.line);
                if let Some(line) = line {
                    used.insert(line.number);
                }
                Moment {
                    line,
                    role: beat.role,
                }
            })
            .collect();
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
            Bin::TalkingHead | Bin::BRoll | Bin::Photo => Reframe::TrackSubject,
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
    fn choose(
        &self,
        m: Moment<'_>,
        piece: usize,
        brief: &Brief,
        pattern: Option<&ShotPattern>,
    ) -> &'a Media {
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
        let preferred = match (brief.builtin, brief.audience, m.role, piece) {
            (Builtin::Testimonial | Builtin::Podcast, _, _, 0) | (_, Audience::Team, _, 0) => {
                TalkingHead
            }
            (Builtin::Changelog, _, _, _)
            | (_, Audience::Developers, Role::Demo | Role::Proof | Role::Solution, _) => {
                ScreenRecording
            }
            (_, Audience::Customers, Role::Proof | Role::Cta, _) => BRoll,
            (Builtin::Reel, _, _, 1) => BRoll,
            _ => preferred,
        };
        let preferred = pattern.map_or(preferred, |s| s.bin);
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
                (
                    bad,
                    unmatched,
                    pattern.is_some() && source.bin != preferred,
                    repeat,
                    source.bin != preferred,
                )
            })
            .unwrap()
    }
    fn compose(&mut self, m: Moment<'_>, length: usize, index: usize, brief: &Brief) -> Beat {
        let duration = seconds(length);
        let template = brief
            .template
            .as_ref()
            .filter(|_| self.strategy == Strategy::Custom)
            .and_then(|t| t.beats.get(index));
        let kit = brief.look();
        let mut b = Beat {
            role: m.role,
            script_line: m
                .line
                .map(|l| l.number)
                .filter(|_| !self.library.lines.is_empty()),
            duration_s: duration,
            clips: vec![],
            captions: template.is_none_or(|b| b.captions),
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
                let group = match kit.captions {
                    CaptionLook::Emphasis => 3,
                    CaptionLook::Minimal => 7,
                    CaptionLook::Center => 4,
                    CaptionLook::Standard => self.style.map_or(6, |s| {
                        s.captions.words_per_line.round().clamp(2., 10.) as usize
                    }),
                };
                for chunk in words.chunks(group) {
                    let at_s = (chunk[0].start - voice_in).max(0.);
                    let end_s = (chunk.last().unwrap().end - voice_in).min(duration);
                    let mut text = chunk
                        .iter()
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    if kit.captions == CaptionLook::Emphasis
                        || (kit.captions == CaptionLook::Standard
                            && self
                                .style
                                .is_some_and(|style| style.captions.case == style_lib::Case::Upper))
                    {
                        text = text.to_uppercase();
                    } else if kit.captions == CaptionLook::Standard
                        && self
                            .style
                            .is_some_and(|s| s.captions.case == style_lib::Case::Lower)
                    {
                        text = text.to_lowercase();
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
            let pattern = template.and_then(|b| b.shots.get(piece));
            let source = self.choose(m, piece, brief, pattern);
            let available = if source.probe.fps == 0. {
                length
            } else {
                (source.probe.duration * FPS).floor() as usize
            };
            let remaining = length - elapsed;
            let ideal = if let Some(shot) = pattern {
                frames(shot.duration_s).max(1)
            } else if remaining * 3 < self.shot * 4 {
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
            if let Some(pattern) = pattern {
                picture.transition_in = pattern.transition;
                picture.punch_in = pattern.punch_in;
            } else if brief.tone == Tone::Bold && piece == 0 {
                picture.punch_in = 1.12;
            }
            if !brief.screen_polish && picture.reframe == Reframe::FollowCursor {
                picture.reframe = Reframe::Center;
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
            } else if index == 0 && !kit.intro.trim().is_empty() {
                kit.intro.as_str()
            } else if m.role == Role::Cta && !kit.outro.trim().is_empty() {
                kit.outro.as_str()
            } else if index == 0 && !brief.title.trim().is_empty() {
                brief.title.as_str()
            } else if kind == GraphicKind::LowerThird {
                m.text()
                    .split_once(',')
                    .map_or(m.text(), |(_, tail)| tail.trim().trim_end_matches('.'))
            } else if self.library.lines.is_empty() {
                crate::text::spoken_title(m.text())
            } else {
                introduced.unwrap_or(m.text())
            };
            if !text.trim().is_empty() {
                b.motion_graphics.push(Graphic {
                    kind,
                    text: bounded_text(text, 200).to_owned(),
                    at_s: 0.,
                    duration_s: if missing { duration } else { duration.min(1.5) },
                });
            }
            if m.role == Role::Cta
                && let Some(logo) = kit.logo(self.library)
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
    brief.look().validate()?;
    if let Some(template) = &brief.template {
        template.validate()?;
    }
    if let Some(series) = &brief.series {
        series.validate()?;
    }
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
    let mood = brief.look().music;
    let track = library
        .media
        .iter()
        .filter(|m| {
            mood != MusicMood::Off && m.bin == Bin::Music && editable(m) && m.probe.duration > 0.
        })
        .min_by_key(|m| match mood {
            MusicMood::Quiet => (m.audio.onsets_per_min * 100.) as i32,
            MusicMood::Energetic => -(m.audio.onsets_per_min * 100.) as i32,
            _ => 0,
        });
    let interval = track.and_then(|t| {
        style_lib::median(
            &t.audio
                .beats
                .windows(2)
                .map(|w| w[1] - w[0])
                .collect::<Vec<_>>(),
        )
    });
    let sync = brief
        .series
        .as_ref()
        .map_or(brief.beat_sync, |s| s.beat_sync)
        && interval.is_some();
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
            let template = brief.template.as_ref().filter(|_| i == 0);
            let strategy = if template.is_some() {
                Strategy::Custom
            } else {
                ALL[i % ALL.len()]
            };
            let total = frames(
                brief
                    .duration_s
                    .unwrap_or_else(|| strategy.target_seconds()),
            );
            let style =
                (strategy == Strategy::StyleMatch && brief.strength > 0. && brief.series.is_none())
                    .then_some(card);
            let mut order = storyboard(lines, strategy, brief, i / ALL.len(), pictures.len());
            let hook = brief.hook.as_ref().filter(|_| total >= frames(3.));
            if let Some(hook) = hook
                && let Some(pos) = order.iter().position(|m| {
                    m.line.is_some_and(|l| Some(l.number) == hook.line)
                        || (hook.line.is_none() && !hook.words.is_empty() && m.text() == hook.words)
                })
            {
                order.remove(pos);
            }
            let remaining = if hook.is_some() {
                total - frames(3.)
            } else {
                total
            };
            let lengths = if remaining == 0 {
                order.clear();
                vec![]
            } else if let Some(t) = template.filter(|t| {
                hook.is_none()
                    && frames(t.duration()) == remaining
                    && t.beats.len() == order.len()
                    && t.beats.iter().zip(&order).all(|(b, m)| {
                        m.take()
                            .is_none_or(|take| take.end - take.start <= b.duration_s)
                    })
            }) {
                let lengths = t
                    .beats
                    .iter()
                    .map(|b| frames(b.duration_s))
                    .collect::<Vec<_>>();
                if lengths.iter().sum::<usize>() == remaining && !lengths.contains(&0) {
                    lengths
                } else {
                    allocate(&mut order, remaining, grid)
                }
            } else {
                allocate(&mut order, remaining, grid)
            };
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
            let rate = if let Some(series) = &brief.series {
                series.median_shot_s
            } else if style.is_some() {
                rate
            } else {
                rate * match brief.tone {
                    Tone::Calm => 1.35,
                    Tone::Bold => 0.8,
                    Tone::Playful => 0.7,
                    Tone::Confident => 1.,
                }
            };
            let shot = if style.is_some() || brief.series.is_some() {
                frames(rate).clamp(3, total.max(3))
            } else {
                ((frames(rate) + grid / 2) / grid * grid).max(grid)
            };
            let mut director = Director {
                strategy,
                version: i,
                pictures: pictures.clone(),
                library,
                style: style.or(brief.style.as_ref().filter(|_| brief.strength >= 0.5)),
                shot,
                serial: 0,
                last: None,
            };
            let mut beats: Vec<_> = order
                .iter()
                .zip(lengths)
                .enumerate()
                .map(|(i, (&moment, n))| {
                    director.compose(moment, n, i + usize::from(hook.is_some()), brief)
                })
                .collect();
            if let Some(hook) = hook {
                beats.insert(0, hook.beat(library, brief)?);
            }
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
                rationale: template.map_or_else(
                    || rationale(strategy).into(),
                    |t| {
                        format!(
                            "Recreate the {} structure with this project's shots.",
                            t.name
                        )
                    },
                ),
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
                    gain_db: template
                        .and_then(|t| t.music_gain_db)
                        .unwrap_or(match mood {
                            MusicMood::Quiet => -17.,
                            MusicMood::Energetic => -7.,
                            _ => -10.,
                        }),
                    beat_sync: sync,
                    duck_db: if !brief.auto_duck {
                        0.
                    } else if let Some(t) = template {
                        t.duck_db
                    } else {
                        style.map_or(-12., |s| s.audio.music_ducking_db)
                    },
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
