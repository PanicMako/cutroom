//! Detect short lines being typed from geometry alone. We keep intervals,
//! not keystrokes or recognized text.
use super::{H, Point, W};
use crate::Span;

#[derive(Default)]
pub(super) struct Typing {
    start: Point,
    last: Point,
    count: usize,
}
impl Typing {
    pub fn sample(
        &mut self,
        point: &Point,
        bounds: [usize; 4],
        after_pause: bool,
        spans: &mut Vec<Span>,
    ) {
        let [left, top, right, bottom] = bounds;
        // A key press changes a few adjacent pixels after a still frame.
        // Continuous motion, vertical scrolling and blinking carets do not
        // make an advancing line of text.
        if !after_pause || right - left > W / 10 || bottom - top > H / 7 {
            return;
        }
        let dt = point.at - self.last.at;
        let dx = point.x - self.last.x;
        if self.count == 0
            || !(0.05..=0.69).contains(&dt)
            || !(-0.005..=0.067).contains(&dx)
            || (point.y - self.start.y).abs() > 0.035
        {
            self.count = 0;
            self.start = point.clone();
        }
        self.count += 1;
        self.last = point.clone();
        if self.count >= 4 && point.x - self.start.x > 0.018 {
            let span = Span {
                start: (self.start.at - 0.08).max(0.),
                end: point.at + 0.10,
            };
            if let Some(last) = spans.last_mut().filter(|s| s.end >= span.start) {
                last.end = span.end;
            } else {
                spans.push(span);
            }
        }
    }
}
#[test]
fn a_moving_pointer_or_blinking_caret_alone_is_not_typing() {
    let infer = |dx: f64, pause: bool| {
        let mut state = Typing::default();
        let mut spans = vec![];
        for i in 0..9 {
            state.sample(
                &Point {
                    at: 1. + i as f64 * 0.15,
                    x: 0.3 + i as f64 * dx,
                    y: 0.45,
                },
                [40, 40, 43, 43],
                pause,
                &mut spans,
            );
        }
        spans
    };
    assert!(infer(0., true).is_empty());
    assert!(infer(0.012, false).is_empty());
    let spans = infer(0.012, true);
    assert_eq!(spans.len(), 1);
    assert!((spans[0].start - 0.92).abs() < 0.001 && (spans[0].end - 2.3).abs() < 0.001);
}
