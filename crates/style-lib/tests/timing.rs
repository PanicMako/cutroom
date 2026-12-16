//! Phone recordings can change cadence without changing playback speed.
use anyhow::Result;
use media_brain::{Index, Options, probe};
use std::{fs, process::Command};

#[test]
fn variable_rate_shots_follow_presentation_time_in_the_index_and_style_card() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("shoot");
    fs::create_dir(&source)?;
    for (name, size) in [("direct", "320x180"), ("proxy", "2048x1152")] {
        let clip = source.join(format!("{name}.mp4"));
        // Five frames per second for three seconds, then thirty per second.
        // Frame 15 is the cut, well after the average-rate estimate of 0.9 s.
        let status = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &format!("color=c=black:s={size}:r=30:d=3"),
                "-f",
                "lavfi",
                "-i",
                &format!("color=c=white:s={size}:r=30:d=3.5"),
                "-filter_complex",
                r"[0:v][1:v]concat=n=2:v=1:a=0,select=if(lt(t\,3)\,not(mod(n\,6))\,1)",
                "-fps_mode",
                "vfr",
                "-c:v",
                "libx264",
                "-threads",
                "1",
            ])
            .arg(&clip)
            .status()?;
        assert!(status.success());
        let metadata = probe(&clip)?;
        assert!(15. / metadata.fps < 1.);
        assert_eq!(metadata.needs_proxy(), name == "proxy");
    }
    let mut index = Index::open(&temp.path().join("edit"))?;
    index.scan(&source, &Options::default(), |_| {})?;
    let saved = index.load()?;
    assert_eq!(saved.media.len(), 2);
    for media in &saved.media {
        let shots = media.shots();
        assert_eq!(shots.len(), 2);
        assert_eq!(shots[0].end, 3., "{}", media.name());
        assert_eq!(shots[1].start, 3.);
        assert_eq!(media.visual.cuts, [15]);
        assert_eq!(media.visual.frames, 120);
        assert!(media.visual.subject.iter().any(|p| p.at == 3.));
        let timestamps = media.frames.iter().map(|f| f.at).collect::<Vec<_>>();
        assert_eq!(timestamps, [0., 3., 6.]);
        let keyframe = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&media.frames[1].path)
            .args([
                "-vf",
                "scale=1:1",
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()?;
        assert!(keyframe.status.success() && keyframe.stdout[0] > 230);
    }
    let card = style_lib::analyze(&source.join("direct.mp4"), "Variable speed")?;
    assert_eq!(card.hook.first_cut_s, 3.);
    assert_eq!(card.pacing.median_shot_s, 3.25);
    assert_eq!(card.pacing.p90_shot_s, 3.5);
    Ok(())
}
