use planner::EditPlan;
use std::fmt::Write;
fn clock(seconds: f64, separator: char) -> String {
    let ms = (seconds * 1000.).round() as usize;
    format!(
        "{:02}:{:02}:{:02}{}{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        separator,
        ms % 1000
    )
}
pub(crate) fn subtitles(cues: &[planner::Caption], web: bool) -> String {
    let (mut output, separator) = if web {
        (String::from("WEBVTT\n\n"), '.')
    } else {
        (String::new(), ',')
    };
    for (i, cue) in cues.iter().enumerate() {
        writeln!(
            &mut output,
            "{}\n{} --> {}\n{}\n",
            i + 1,
            clock(cue.at_s, separator),
            clock(cue.end_s, separator),
            cue.text.trim()
        )
        .unwrap();
    }
    output
}
pub fn srt(plan: &EditPlan) -> String {
    subtitles(&plan.cues(), false)
}
pub fn vtt(plan: &EditPlan) -> String {
    subtitles(&plan.cues(), true)
}
#[test]
fn rounded_boundaries_carry_into_next_minute() {
    assert_eq!(clock(3599.9999, ','), "01:00:00,000");
    assert_eq!(clock(70.0049, '.'), "00:01:10.005");
}
