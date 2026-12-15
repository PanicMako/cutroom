//! Numeric style metrics. Reference files are never part of an edit.
pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() || values.iter().any(|x| !x.is_finite()) {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    Some(sorted[(n - 1) / 2].midpoint(sorted[n / 2]))
}
#[test]
fn handles_even_and_odd_samples() {
    assert_eq!(median(&[5., 1., 9., 3.]), Some(4.));
    assert_eq!(median(&[1., 3., 2.]), Some(2.));
    assert_eq!(median(&[f64::NAN]), None);
    assert_eq!(median(&[]), None);
}

mod card;
pub use card::*;
mod analyze;
pub use analyze::{analyze, analyze_many, shot_lengths, starters};

mod taste;
pub use taste::{DropOff, Feedback, Taste, drop_offs};
