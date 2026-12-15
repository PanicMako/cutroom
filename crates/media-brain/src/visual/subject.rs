//! A lightweight, non-identifying point of interest. An upper-frame, oval
//! region with bilateral detail is a better target than background outlines
//! in an interview. Fall back to edge saliency when a region is ambiguous.
use super::{H, N, Stats, W};

fn candidate(rgb: &[u8; 3]) -> bool {
    let [r, g, b] = rgb.map(i32::from);
    let cb = 128 + ((-43 * r - 85 * g + 128 * b) >> 8);
    let cr = 128 + ((128 * r - 107 * g - 21 * b) >> 8);
    (76..=133).contains(&cb)
        && (134..=184).contains(&cr)
        && r > g + 5
        && g > b - 10
        && r - b > 10
        && g > 25
}

pub(super) fn locate(frame: &[u8], stats: &Stats) -> (f64, f64) {
    // Remove narrow bridges connecting a foreground region to a similarly
    // colored wall. Leave a one-pixel border so a row cannot wrap around.
    let mask = frame
        .as_chunks::<3>()
        .0
        .iter()
        .map(candidate)
        .collect::<Vec<_>>();
    let mut active = vec![false; N];
    for y in 1..H - 1 {
        for x in 1..W - 1 {
            let i = y * W + x;
            active[i] = mask[i] && mask[i - 1] && mask[i + 1] && mask[i - W] && mask[i + W];
        }
    }
    let mut best = (0., stats.subject);
    let mut stack = Vec::new();
    for first in W..N - W {
        if !std::mem::take(&mut active[first]) {
            continue;
        }
        let (mut x0, mut x1, mut y0, mut y1) = (W, 0, H, 0);
        stack.push(first);
        let mut area = 0;
        while let Some(i) = stack.pop() {
            x0 = x0.min(i % W);
            x1 = x1.max(i % W);
            y0 = y0.min(i / W);
            y1 = y1.max(i / W);
            area += 1;
            for n in [i - 1, i + 1, i - W, i + W] {
                if std::mem::take(&mut active[n]) {
                    stack.push(n);
                }
            }
        }
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        if w < 10
            || h < 9
            || w > W / 2
            || h > H * 3 / 4
            || y0 > H / 2
            || 5 * w < 2 * h
            || 3 * w > 5 * h
            || area * 5 < w * h
        {
            continue;
        }
        // Demand structure on both sides inside the region. Flat fills,
        // UI blocks and dark lines at its outer border carry no weight.
        let (mut left, mut right, mut paired) = (0, 0, 0);
        let (top, bottom) = (y0 + h / 8, y0 + h * 3 / 5);
        for y in top..=bottom {
            let (mut a, mut b) = (0, 0);
            for d in w / 7..w / 2 {
                a += usize::from(stats.edges[y * W + x0 + d]);
                b += usize::from(stats.edges[y * W + x1 - d]);
            }
            left += a;
            right += b;
            paired += a.min(b);
        }
        let min_detail = ((bottom - top + 1) * w / 40).max(4);
        if paired < min_detail || left.max(right) > 3 * left.min(right) {
            continue;
        }
        let score = (area as f64).sqrt() * (paired as f64).sqrt();
        if score > best.0 {
            best = (
                score,
                (
                    (x0 + x1 + 1) as f64 / (2 * W) as f64,
                    (y0 as f64 + h as f64 * 0.4) / H as f64,
                ),
            );
        }
    }
    best.1
}

#[test]
fn uniform_warm_color_does_not_override_the_fallback() {
    let mut rgb = vec![0u8; 3 * N];
    for y in 15..55 {
        for x in 91..124 {
            let i = 3 * (y * W + x);
            rgb[i..i + 3].copy_from_slice(&[158, 104, 78]);
        }
    }
    let mut stats = super::frame_stats(&rgb);
    stats.subject = (0.35, 0.35);
    assert_eq!(locate(&rgb, &stats), stats.subject);
}
