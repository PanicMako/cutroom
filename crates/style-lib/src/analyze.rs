use crate::*;
use anyhow::{Result, ensure};
use media_brain::{MediaKind, analyze_audio, analyze_visual, probe};
use std::path::Path;
use uuid::Uuid;

pub fn shot_lengths(cuts: &[u64], frames: u64, fps: f64) -> Result<Vec<f64>> {
    ensure!(
        frames > 0 && fps > 0. && fps.is_finite(),
        "Style references need a video track with a known frame rate."
    );
    let mut out = Vec::with_capacity(cuts.len() + 1);
    let mut last = 0;
    for &boundary in cuts.iter().chain(std::iter::once(&frames)) {
        ensure!(
            boundary > last && boundary <= frames,
            "Check the shot order before measuring pacing."
        );
        out.push((boundary - last) as f64 / fps);
        last = boundary;
    }
    Ok(out)
}

/// No project or cache handle is accepted here. Source paths and decoded
/// samples have no route into the persisted schema.
pub fn analyze(file: &Path, name: &str) -> Result<StyleCard> {
    ensure!(
        file.is_file() && media_brain::kind(file) == Some(MediaKind::Video),
        "Drop the video files you want to learn from."
    );
    let p = probe(file)?;
    let v = analyze_visual(file, &p)?;
    let a = if p.channels > 0 {
        analyze_audio(file, p.channels)?
    } else {
        Default::default()
    };
    let mut lengths = v
        .shots(&p)
        .into_iter()
        .map(|s| s.end - s.start)
        .collect::<Vec<_>>();
    ensure!(
        lengths.len() == v.cuts.len() + 1,
        "Check the frame timestamps in the style reference."
    );
    let first = lengths[0];
    let typical = lengths.iter().sum::<f64>();
    let per_min = 60. / typical;
    lengths.sort_by(f64::total_cmp);
    let median = median(&lengths).unwrap();
    let p90 = lengths[(lengths.len() * 9).div_ceil(10) - 1];
    let cuts = v.cuts.len();
    let fast = median <= 1.8;
    let captions = v.text_fraction > 0.22;
    let hard = if cuts > 0 {
        v.hard_cuts as f64 / cuts as f64
    } else {
        0.
    };
    let whip = (v.pans as f64 / (v.pans as usize + cuts).max(1) as f64).min(1. - hard);
    let text_pos = match v.text_y {
        y if y < 0.33 => Position::Top,
        y if y < 0.58 => Position::Center,
        y if y < 0.85 => Position::CenterLower,
        _ => Position::Bottom,
    };
    // Irregular isolated transients are SFX candidates. A regular pulse is a
    // music bed. These are estimates, like the caption and hook categories.
    let sfx = if a.music_like {
        0.
    } else {
        a.onsets_per_min * 0.18
    };
    StyleCard {
        id: Uuid::nil(),
        name: name.to_owned(),
        source_count: 1,
        pacing: Pacing {
            median_shot_s: median,
            p90_shot_s: p90,
            cuts_per_min: cuts as f64 * per_min,
        },
        hook: Hook {
            first_cut_s: first,
            text_on_screen_in_first_3s: v.text_early,
            pattern: if v.text_early && fast {
                HookPattern::BoldClaim
            } else if first > 2.5 {
                HookPattern::Question
            } else {
                HookPattern::ResultFirst
            },
        },
        captions: Captions {
            present: captions,
            words_per_line: if captions {
                (v.text_runs / 4.5).round().clamp(1., 14.)
            } else {
                0.
            },
            position: if captions { text_pos } else { Position::Bottom },
            animation: if fast && captions {
                Animation::Pop
            } else {
                Animation::Static
            },
            case: if fast && captions {
                Case::Upper
            } else {
                Case::Sentence
            },
        },
        camera: Camera {
            punch_in_rate_per_min: v.zooms as f64 * per_min,
            zoom_ease: if fast { Ease::FastOut } else { Ease::Smooth },
        },
        transitions: Transitions {
            hard_cut_ratio: hard,
            whip_ratio: whip,
            other: (1. - hard - whip).max(0.),
        },
        color: Color {
            contrast: v.contrast.clamp(0., 1.),
            saturation: v.saturation.clamp(0., 1.),
            warmth: v.warmth,
        },
        audio: Sound {
            music_energy: (a.energy * 5.).clamp(0., 1.),
            sfx_per_min: sfx,
            music_ducking_db: -a.dynamic_db.clamp(0., 24.),
        },
        length_s: Length { typical },
        broll_cover_ratio: (1. - v.skin_fraction * 4.).clamp(0., 1.),
    }
    .identified()
}

pub fn analyze_many(files: &[impl AsRef<Path>], name: &str) -> Result<StyleCard> {
    ensure!(
        !files.is_empty(),
        "Drop the video files you want to learn from."
    );
    let mut cards = vec![];
    for path in files {
        let path = path.as_ref();
        if path.is_dir() {
            for source in media_brain::reference_sources(path)? {
                if media_brain::kind(&source) == Some(MediaKind::Video) {
                    cards.push(analyze(&source, name)?)
                }
            }
        } else {
            cards.push(analyze(path, name)?)
        }
    }
    ensure!(!cards.is_empty(), "Choose a folder containing video files.");
    blend(name, &cards.iter().map(|c| (c, 1.)).collect::<Vec<_>>())
}

pub fn starters() -> [StyleCard; 4] {
    [
        (
            "Fast tech",
            1.4,
            0.6,
            38.,
            3.,
            6.,
            0.8,
            58.,
            0.45,
            HookPattern::BoldClaim,
        ),
        (
            "Calm cinematic",
            4.8,
            3.2,
            11.,
            7.,
            0.5,
            0.22,
            90.,
            0.72,
            HookPattern::Question,
        ),
        (
            "Energetic reel",
            0.75,
            0.45,
            80.,
            2.,
            16.,
            0.92,
            15.,
            0.58,
            HookPattern::ResultFirst,
        ),
        (
            "Clean product demo",
            2.5,
            1.8,
            23.,
            5.,
            2.,
            0.38,
            45.,
            0.35,
            HookPattern::ResultFirst,
        ),
    ]
    .map(
        |(name, median, first, cuts, words, zooms, energy, typical, broll, pattern)| {
            let fast = median < 2.;
            StyleCard {
                id: Uuid::nil(),
                name: name.into(),
                source_count: 0,
                pacing: Pacing {
                    median_shot_s: median,
                    p90_shot_s: median * 1.9,
                    cuts_per_min: cuts,
                },
                hook: Hook {
                    first_cut_s: first,
                    text_on_screen_in_first_3s: fast,
                    pattern,
                },
                captions: Captions {
                    present: true,
                    words_per_line: words,
                    position: if fast {
                        Position::CenterLower
                    } else {
                        Position::Bottom
                    },
                    animation: if fast {
                        Animation::Pop
                    } else {
                        Animation::Static
                    },
                    case: if fast { Case::Upper } else { Case::Sentence },
                },
                camera: Camera {
                    punch_in_rate_per_min: zooms,
                    zoom_ease: if fast { Ease::FastOut } else { Ease::Smooth },
                },
                transitions: if fast {
                    Transitions {
                        hard_cut_ratio: 0.91,
                        whip_ratio: 0.06,
                        other: 0.03,
                    }
                } else {
                    Transitions {
                        hard_cut_ratio: 0.68,
                        whip_ratio: 0.,
                        other: 0.32,
                    }
                },
                color: Color {
                    contrast: 0.38 + energy * 0.42,
                    saturation: 0.25 + energy * 0.45,
                    warmth: if fast { -0.06 } else { 0.13 },
                },
                audio: Sound {
                    music_energy: energy,
                    sfx_per_min: zooms * 2.,
                    music_ducking_db: if fast { -12. } else { -16. },
                },
                length_s: Length { typical },
                broll_cover_ratio: broll,
            }
            .identified()
            .expect("valid built-in style")
        },
    )
}
