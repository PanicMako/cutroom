//! Calculate editable Motion keyframes in sequence coordinates. Locations in
//! the index are normalized to the original image, so proxies use the same path.
use media_brain::{Point, Visual};
use planner::{Clip, Reframe};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraKey {
    pub time: f64,
    pub scale: f64,
    pub x: f64,
    pub y: f64,
    pub focus: [f64; 2],
    pub click: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CameraTrack {
    pub media_id: String,
    pub source: (u32, u32),
    pub at: f64,
    pub keys: Vec<CameraKey>,
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Symmetric temporal smoothing resists one-frame cursor glitches. Stop
/// interpolating across long periods of inactivity or unrelated screen cuts.
pub fn focus(points: &[Point], time: f64, radius: f64) -> [f64; 2] {
    if points.is_empty() {
        return [0.5, 0.5];
    }
    let low = points.partition_point(|p| p.at < time - radius);
    let high = points.partition_point(|p| p.at <= time + radius);
    let mut sum = [0.; 3];
    for p in &points[low..high] {
        let weight = smooth(1. - (p.at - time).abs() / radius);
        sum[0] += p.x * weight;
        sum[1] += p.y * weight;
        sum[2] += weight;
    }
    if sum[2] > 1e-5 {
        [
            (sum[0] / sum[2]).clamp(0., 1.),
            (sum[1] / sum[2]).clamp(0., 1.),
        ]
    } else {
        let last = points.partition_point(|p| p.at <= time).saturating_sub(1);
        [points[last].x.clamp(0., 1.), points[last].y.clamp(0., 1.)]
    }
}
fn click_weight(time: f64, click: f64) -> f64 {
    // Anticipate the click, hold the result, then ease back to the context.
    smooth((time - click + 0.38) / 0.36) * smooth((click + 0.95 - time) / 0.52)
}
fn position(extent: f64, source: f64, focus: f64, screen: bool) -> f64 {
    let room = (source - extent).max(0.) * 0.5;
    // Keep the menu bar, dock and recording controls out of view. Relax
    // that margin only when the recorded action occurs on the edge itself.
    let room = if screen {
        let margin = 0.035_f64.min(focus.min(1. - focus) * 0.65);
        (room - source * margin).max(0.)
    } else {
        room
    };
    extent * 0.5 + ((0.5 - focus) * source).clamp(-room, room)
}
pub fn keys(
    visual: &Visual,
    clip: &Clip,
    size: (u32, u32),
    source: (u32, u32),
    fps: f64,
) -> Vec<CameraKey> {
    timed_keys(visual, clip, size, source, fps, None)
}
pub(crate) fn timed_keys(
    visual: &Visual,
    clip: &Clip,
    size: (u32, u32),
    source: (u32, u32),
    fps: f64,
    clock: Option<&[usize]>,
) -> Vec<CameraKey> {
    let (w, h) = (size.0 as f64, size.1 as f64);
    let (sw, sh) = (source.0.max(1) as f64, source.1.max(1) as f64);
    let cursor = clip.reframe == Reframe::FollowCursor;
    let follow = cursor || clip.reframe == Reframe::TrackSubject;
    let fit = if clip.reframe == Reframe::None {
        (w / sw).min(h / sh)
    } else {
        (w / sw).max(h / sh)
    };
    // Stay inside all four media edges, including during animated zooms.
    let base = fit
        * clip.punch_in.max(if clip.reframe == Reframe::None {
            0.1
        } else {
            1.
        });
    let n = (clip.duration() * fps).round().max(1.) as usize;
    let step = if cursor {
        (fps / 8.).round().max(1.) as usize
    } else {
        (fps / 2.).round().max(1.) as usize
    };
    let mut samples = vec![0];
    if follow && (cursor || (base * sw - w).abs() > 1. || (base * sh - h).abs() > 1.) {
        samples.extend((step..n).step_by(step));
        samples.push(n - 1);
    }
    if cursor {
        for click in visual
            .clicks
            .iter()
            .filter(|p| p.at >= clip.in_s - 1. && p.at <= clip.out_s + 0.4)
        {
            for delta in [-0.38, -0.2, 0., 0.42, 0.68, 0.95] {
                let frame = (((click.at + delta - clip.in_s) / clip.speed) * fps).round();
                if frame >= 0. && frame < n as f64 {
                    samples.push(frame as usize);
                }
            }
        }
    }
    samples.sort_unstable();
    samples.dedup();
    let mut output = vec![];
    for at in samples {
        let time = at as f64 / fps;
        let source_frame = clock.and_then(|c| c.get(at)).copied().unwrap_or(at);
        let source_time = clip.in_s + source_frame as f64 / fps * clip.speed;
        let mut point = match clip.reframe {
            Reframe::TrackSubject => focus(&visual.subject, source_time, 0.85),
            Reframe::FollowCursor => focus(&visual.cursor, source_time, 0.38),
            _ => [0.5, 0.5],
        };
        let mut zoom = 1.;
        let mut click = false;
        if cursor {
            // Crop the outer UI chrome. Hold the action, rather than following
            // the outgoing cursor while the click feedback is visible.
            zoom = 1.08;
            if let Some((action, weight)) = visual
                .clicks
                .iter()
                .map(|p| (p, click_weight(source_time, p.at)))
                .filter(|(_, amount)| *amount > 0.)
                .max_by(|a, b| a.1.total_cmp(&b.1))
            {
                point[0] += weight * (action.x - point[0]);
                point[1] += weight * (action.y - point[1]);
                zoom += weight * if w < h { 0.18 } else { 0.32 };
                click = weight > 0.99;
            }
        }
        let scale = base * zoom;
        let x = position(w, sw * scale, point[0], cursor);
        let y = position(h, sh * scale, point[1], cursor);
        output.push(CameraKey {
            time,
            scale: scale * 100.,
            x,
            y,
            focus: point,
            click,
        });
    }
    if let Some(first) = output.first().copied()
        && output.iter().all(|k| {
            (k.scale - first.scale).abs() < 0.001
                && (k.x - first.x).abs() < 0.5
                && (k.y - first.y).abs() < 0.5
        })
    {
        output.truncate(1);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use planner::{Track, Transition};
    fn clip(reframe: Reframe) -> Clip {
        Clip {
            in_s: 1.,
            out_s: 4.,
            offset_s: 0.,
            speed: 1.,
            reframe,
            punch_in: 1.,
            gain_db: 0.,
            track: Track::BRoll,
            media_id: "source".into(),
            transition_in: Transition::Cut,
        }
    }
    #[test]
    fn smart_crop_follows_an_off_center_subject_and_fills_the_frame() {
        let v = Visual {
            subject: vec![
                Point {
                    at: 1.,
                    x: 0.22,
                    y: 0.6,
                },
                Point {
                    at: 3.,
                    x: 0.82,
                    y: 0.5,
                },
            ],
            ..Default::default()
        };
        for (w, h) in [(1080, 1920), (1080, 1080)] {
            let keys = keys(&v, &clip(Reframe::TrackSubject), (w, h), (1920, 1080), 24.);
            assert!(keys[0].x > w as f64 * 0.5);
            assert!(keys.last().unwrap().x < (w as f64 / 2.));
            for key in keys {
                let [x, y] = key.focus;
                let scale = key.scale / 100.;
                let (x, y) = (
                    key.x + (x - 0.5) * 1920. * scale,
                    key.y + (y - 0.5) * 1080. * scale,
                );
                assert!((0.0..=w as f64).contains(&x) && (0.0..=h as f64).contains(&y));
                assert!(key.x - 960. * scale < 0.001 && key.x + 960. * scale >= w as f64 - 0.001);
                assert!(key.y - 540. * scale < 0.001 && key.y + 540. * scale >= h as f64 - 0.001);
            }
        }
    }
    #[test]
    fn mouse_noise_is_smoothed_and_the_click_gets_a_zoom() {
        let path = (0..40)
            .map(|n| Point {
                at: n as f64 / 10.,
                x: if n == 20 { 0.9 } else { 0.3 },
                y: 0.4,
            })
            .collect::<Vec<_>>();
        assert!(focus(&path, 2., 0.4)[0] < 0.5);
        let visual = Visual {
            cursor: path,
            clicks: vec![Point {
                at: 2.,
                x: 0.3,
                y: 0.4,
            }],
            ..Default::default()
        };
        let keys = keys(
            &visual,
            &clip(Reframe::FollowCursor),
            (640, 360),
            (640, 360),
            24.,
        );
        let at = keys.iter().find(|k| k.time == 1.).unwrap();
        assert!(at.click && at.scale > keys[0].scale * 1.2);
        assert!((at.focus[0] - 0.3).abs() < 0.01);
        assert_eq!(keys.last().unwrap().scale, keys[0].scale);
    }
}
