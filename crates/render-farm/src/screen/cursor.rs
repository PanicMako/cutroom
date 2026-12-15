//! Move an isolated moving pointer only where surrounding frames agree on
//! what lies underneath it. Keep ambiguous areas, clicks and text untouched.
use crate::framing::focus;
use media_brain::Visual;

pub(super) struct Screen<'a> {
    pub visual: &'a Visual,
    pub width: usize,
    pub height: usize,
}
impl Screen<'_> {
    fn motion(&self, t: f64) -> Option<([f64; 2], [i32; 2])> {
        let path = &self.visual.cursor;
        let first = path.partition_point(|p| p.at < t - 0.24);
        let last = path.partition_point(|p| p.at <= t + 0.24);
        if last - first < 4
            || path[first].at >= t
            || path[last - 1].at <= t
            || self.visual.clicks.iter().any(|p| (t - p.at).abs() < 0.23)
            || self
                .visual
                .typing
                .iter()
                .any(|p| (p.start..=p.end).contains(&t))
        {
            return None;
        }
        let raw = focus(path, t, 0.1);
        let stable = focus(path, t, 0.25);
        let dimensions = [self.width, self.height];
        let center = std::array::from_fn(|i| raw[i] * dimensions[i] as f64);
        let shift = std::array::from_fn(|i| {
            let delta = (stable[i] - raw[i]).clamp(-0.018, 0.018);
            (delta * dimensions[i] as f64).round() as i32
        });
        (shift != [0, 0]).then_some((center, shift))
    }

    pub fn stabilize(
        &self,
        t: f64,
        prev: &[u8],
        input: &[u8],
        next: &[u8],
        output: &mut [u8],
    ) -> bool {
        let Some(([x, y], [dx, dy])) = self.motion(t) else {
            return false;
        };
        let (w, h) = (self.width, self.height);
        let r = ((h as f64 * 0.135) as usize).clamp(20, 180);
        let x0 = (x as usize).saturating_sub(r);
        let y0 = (y as usize).saturating_sub(r);
        let x1 = (x as usize + r).min(w);
        let y1 = (y as usize + r).min(h);
        let mut pixels = Vec::new();
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0, 0);
        let mut neutral = 0;
        let mut dark = 0;
        let mut light = 0;
        for row in y0..y1 {
            for col in x0..x1 {
                let i = 3 * (row * w + col);
                let (a, b, c) = (&prev[i..i + 3], &input[i..i + 3], &next[i..i + 3]);
                let mut back = [0; 3];
                let mut difference = 0;
                let mut noise = 0;
                for j in 0..3 {
                    noise = noise.max(a[j].abs_diff(c[j]));
                    back[j] = u8::midpoint(a[j], c[j]);
                    difference = difference.max(b[j].abs_diff(back[j]));
                }
                if noise > 24 || difference < 23 {
                    continue;
                }
                let min = b[0].min(b[1]).min(b[2]);
                let max = b[0].max(b[1]).max(b[2]);
                neutral += usize::from(max - min < 45);
                dark += usize::from(max < 76);
                light += usize::from(min > 190);
                min_x = min_x.min(col);
                max_x = max_x.max(col);
                min_y = min_y.min(row);
                max_y = max_y.max(row);
                let (u, v) = (col as i32 + dx, row as i32 + dy);
                if u < 0 || v < 0 || u >= w as i32 || v >= h as i32 {
                    return false;
                }
                pixels.push((i, 3 * (v as usize * w + u as usize), back));
            }
        }
        let size = pixels.len();
        if size < 12 || neutral * 3 < size || dark.max(light) * 4 < size {
            return false;
        }
        let (bw, bh) = (max_x - min_x + 1, max_y - min_y + 1);
        // Avoid spreading type, window changes or transient notifications.
        if bw > r
            || bh > r
            || bh < 4
            || bw < 3
            || bw > 2 * bh
            || bh > 4 * bw
            || size * 8 < bw * bh
            || size * 10 > 9 * bw * bh
        {
            return false;
        }
        let offset = (x - (max_x + min_x) as f64 * 0.5).hypot(y - (max_y + min_y) as f64 * 0.5);
        if offset > r as f64 * 0.75 {
            return false;
        }
        for &(i, _, background) in &pixels {
            output[i..i + 3].copy_from_slice(&background);
        }
        for (i, target, back) in pixels {
            // Estimate opacity against the old background. Reblend antialiased
            // edges at the new position rather than carrying a rectangle over.
            let original = &input[i..i + 3];
            let src = original.iter().map(|&b| b as f32).sum::<f32>() / 3.;
            let bg = back.iter().map(|&b| b as f32).sum::<f32>() / 3.;
            let ink = if src < bg { 0. } else { 255. };
            let alpha = ((src - bg).abs() / (ink - bg).abs().max(1.)).clamp(0., 1.);
            for j in 0..3 {
                output[target + j] = (original[j] as f32
                    + (output[target + j] as f32 - back[j] as f32) * (1. - alpha))
                    .round()
                    .clamp(0., 255.) as u8;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_brain::Point;
    fn pointer(x: usize) -> Vec<u8> {
        let mut image = vec![184; 3 * 320 * 180];
        for row in 0..15 {
            let start = 3 * ((83 + row) * 320 + x - 4);
            image[start..start + 3 * (1 + row / 2)].fill(12);
        }
        image
    }
    #[test]
    fn jitter_moves_toward_the_smoothed_path_without_a_ghost() {
        let mut visual = Visual {
            cursor: (0..21)
                .map(|i| Point {
                    at: i as f64 / 10.,
                    x: (if i == 10 { 165. } else { 160. }) / 320.,
                    y: 0.5,
                })
                .collect(),
            ..Default::default()
        };
        let (before, now, after) = (pointer(135), pointer(165), pointer(188));
        let mut output = now.clone();
        let screen = Screen {
            visual: &visual,
            width: 320,
            height: 180,
        };
        let Some((_, [dx, 0])) = screen.motion(1.) else {
            panic!("Missing horizontal smoothing")
        };
        assert!((-5..0).contains(&dx));
        assert!(screen.stabilize(1., &before, &now, &after, &mut output));
        assert_eq!(output, pointer((165 + dx) as usize));
        visual.clicks.push(Point {
            at: 1.,
            x: 0.5,
            y: 0.5,
        });
        let locked = Screen {
            visual: &visual,
            width: 320,
            height: 180,
        };
        assert!(!locked.stabilize(1., &before, &now, &after, &mut output));
    }
}
