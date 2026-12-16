use anyhow::Result;
use media_brain::{Bin, Index, Library, Media, Options, analyze_visual, hash, probe};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};
fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/launch-demo")
        .canonicalize()
        .expect("Run just fixtures before the media contract.")
}
fn expect() -> toml::Value {
    toml::from_str(include_str!("../../../fixtures/expected.toml")).unwrap()
}
fn lookup<'a>(lib: &'a Library, file: &str) -> &'a Media {
    lib.media
        .iter()
        .find(|m| m.name() == file)
        .unwrap_or_else(|| panic!("Missing {file}"))
}
#[test]
fn acceptance_against_independent_truth() -> Result<()> {
    let r = tempfile::tempdir()?;
    let truth = expect();
    let dir = fixtures();
    let mut db = Index::open(r.path())?;
    let opts = Options::default();
    let reports = Mutex::new(vec![]);
    let lib = db.scan(&dir, &opts, |event| reports.lock().unwrap().push(event))?;
    assert_eq!(lib.media.len(), 11);
    assert_eq!(reports.lock().unwrap().len(), 11);
    assert!(
        !lib.media
            .iter()
            .any(|m| m.path.starts_with(dir.join("style-ref")))
    );
    for (name, expected) in truth["transcript"].as_table().unwrap() {
        let m = lookup(&lib, name);
        assert_eq!(m.transcript(), expected.as_str().unwrap());
        assert!(
            m.words
                .iter()
                .all(|w| w.start >= 0. && w.start < w.end && w.end <= m.probe.duration)
        );
        assert!(m.words.windows(2).all(|w| w[0].end <= w[1].start + 1e-6));
    }
    for (name, cuts) in truth["shot_frames"].as_table().unwrap() {
        let path = dir.join(name);
        let actual = if name.starts_with("style-ref/") {
            analyze_visual(&path, &probe(&path)?)?.cuts
        } else {
            lookup(&lib, name).visual.cuts.clone()
        };
        let expected = cuts.as_array().unwrap();
        assert_eq!(actual.len(), expected.len(), "{name}: {actual:?}");
        for (&a, b) in actual.iter().zip(expected) {
            assert!(
                a.abs_diff(b.as_integer().unwrap() as u64) <= 2,
                "{name} cut {a}"
            );
        }
    }
    for (name, flags) in truth["flags"].as_table().unwrap() {
        let m = lookup(&lib, name);
        for flag in flags.as_array().unwrap() {
            assert!(
                m.flags.contains(flag.as_str().unwrap()),
                "{name} missing {flag} from {:?}",
                m.flags
            )
        }
    }
    assert!(lookup(&lib, "intro.mp4").flags.is_empty());
    // Both presenters must remain centered in a 9:16 crop. These are
    // the horizontal anchor positions in the independent fixture drawings.
    for (name, anchor) in [("intro.mp4", 304.), ("demo.mp4", 367.)] {
        let subject = &lookup(&lib, name).visual.subject;
        assert!(subject.len() >= 6);
        for p in subject {
            assert!((p.x * 640. - anchor).abs() < 13., "{name} at {p:?}");
        }
    }
    for (name, points) in truth["clicks_s"].as_table().unwrap() {
        let m = lookup(&lib, name);
        assert!(
            m.visual.typing.is_empty(),
            "Clicks must stay at normal speed"
        );
        assert_eq!(m.visual.clicks.len(), points.as_array().unwrap().len());
        for (actual, expected) in m.visual.clicks.iter().zip(points.as_array().unwrap()) {
            assert!((actual.at - expected.as_float().unwrap()).abs() < 0.05);
        }
    }
    for (bin, names) in truth["bins"].as_table().unwrap() {
        for file in names.as_array().unwrap() {
            let m = lookup(&lib, file.as_str().unwrap());
            assert_eq!(serde_json::to_value(m.bin)?, bin.as_str(), "{file}");
            if m.probe.video_codec.is_some() {
                assert!(
                    !m.frames.is_empty()
                        && m.frames
                            .iter()
                            .all(|f| f.path.metadata().is_ok_and(|md| md.len() > 200))
                );
                assert!(m.frames.windows(2).all(|f| f[1].at - f[0].at <= 3.0001));
                assert!(m.probe.duration - m.frames.last().unwrap().at <= 3.0001);
            }
        }
    }
    let music = lookup(&lib, truth["music"].as_str().unwrap());
    let beats = truth["beats_s"].as_array().unwrap();
    assert_eq!(music.audio.beats.len(), beats.len());
    for (actual, expected) in music.audio.beats.iter().zip(beats) {
        assert!((actual - expected.as_float().unwrap()).abs() <= 0.05);
    }
    assert!(music.audio.music_like);
    assert_eq!(lib.lines.len(), 6);
    assert_eq!(
        lib.missing().map(|l| l.number).collect::<Vec<_>>(),
        vec![truth["missing_line"].as_integer().unwrap() as usize]
    );
    assert_eq!(
        lib.lines[0].matches[0].media_id,
        lookup(&lib, "intro.mp4").id
    );
    let reopened = Index::open(r.path())?;
    assert_eq!(
        serde_json::to_value(&lib)?,
        serde_json::to_value(reopened.load()?)?
    );
    assert_eq!(
        db.search("morning", &[Bin::TalkingHead])?
            .iter()
            .filter(|h| h.distance == 0.)
            .count(),
        2
    );
    assert!(db.search("morning", &[Bin::Music])?.is_empty());
    assert!(
        db.search("Screen recordings", &[])?
            .iter()
            .any(|h| h.media_id == lookup(&lib, "board.mp4").id && h.distance > 0.)
    );
    let first = hash(&dir.join("intro.mp4"))?;
    reports.lock().unwrap().clear();
    db.scan(&dir, &opts, |p| reports.lock().unwrap().push(p))?;
    assert_eq!(
        reports.lock().unwrap().iter().filter(|p| p.cached).count(),
        11
    );
    assert_eq!(first, hash(&dir.join("intro.mp4"))?);
    Ok(())
}
#[test]
fn editing_sidecar_invalidates_transcript_and_replaces_search_rows() -> Result<()> {
    let r = tempfile::tempdir()?;
    let dir = r.path().join("source");
    fs::create_dir(&dir)?;
    let src = dir.join("unknown.mp4");
    fs::copy(fixtures().join("intro.mp4"), &src)?;
    let mut db = Index::open(&r.path().join("project"))?;
    for word in ["falcon", "robin"] {
        fs::write(
            src.with_extension("srt"),
            format!("1\n00:00:01,000 --> 00:00:01,900\n{word}\n"),
        )?;
        let lib = db.scan(&dir, &Options::default(), |p| assert!(!p.cached))?;
        assert_eq!(lib.media[0].transcript(), word);
    }
    assert!(db.search("falcon", &[])?.iter().all(|h| h.text != "falcon"));
    Ok(())
}
#[test]
fn offline_mode_uses_only_supplied_words_and_preserves_indic_marks() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("source");
    fs::create_dir(&dir)?;
    let clip = dir.join("पहली झलक.mp4");
    fs::copy(fixtures().join("intro.mp4"), &clip)?;
    let mut index = Index::open(&temp.path().join("edit"))?;
    let options = Options {
        model: media_brain::Speech::Sidecars.model().into(),
        ..Default::default()
    };
    let silent = index.scan(&dir, &options, |_| {})?;
    assert!(silent.media[0].words.is_empty());
    let line = "मुंबई यात्रा प्रस्तुति বাংলা";
    fs::write(
        clip.with_extension("vtt"),
        format!("WEBVTT\n\n00:00:00.200 --> 00:00:02.200\n{line}\n"),
    )?;
    fs::write(dir.join("script.md"), format!("{line}\nपरसतति\n"))?;
    let indexed = index.scan(&dir, &options, |item| assert!(!item.cached))?;
    assert_eq!(indexed.media[0].transcript(), line);
    assert_eq!(indexed.lines[0].matches.len(), 1);
    assert!(indexed.lines[1].matches.is_empty());
    for (n, word) in line.split_whitespace().enumerate() {
        let result = index.search(word, &[])?;
        assert!(
            result.iter().any(|hit| hit.distance == 0.
                && hit.text == word
                && (hit.at - (0.2 + 0.5 * n as f64)).abs() < 0.001),
            "No exact timestamp for {word} in {result:?}"
        );
    }
    Ok(())
}

#[test]
fn changing_spoken_language_invalidates_cached_words_even_for_the_same_model() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("source");
    fs::create_dir(&dir)?;
    for file in ["intro.mp4", "intro.srt"] {
        fs::copy(fixtures().join(file), dir.join(file))?;
    }
    let mut index = Index::open(&temp.path().join("edit"))?;
    let mut options = media_brain::Speech::Hindi.options();
    options.language = None;
    let first = index.scan(&dir, &options, |p| assert!(!p.cached))?;
    options.language = Some("hi".into());
    let second = index.scan(&dir, &options, |p| assert!(!p.cached))?;
    assert_eq!(first.media[0].words, second.media[0].words);
    index.scan(&dir, &options, |p| assert!(p.cached))?;
    Ok(())
}

#[test]
fn high_resolution_media_creates_real_intra_proxy_and_flags_blur_silence() -> Result<()> {
    let r = tempfile::tempdir()?;
    let dir = r.path().join("source");
    fs::create_dir(&dir)?;
    let source = dir.join("test.mov");
    let status = Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=blue:s=2048x1152:d=0.6:r=10",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:d=0.6",
            "-c:v",
            "libx264",
            "-threads",
            "1",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&source)
        .status()?;
    assert!(status.success());
    let lib = Index::open(&r.path().join("project"))?.scan(&dir, &Options::default(), |_| {})?;
    let m = &lib.media[0];
    assert_eq!(m.source(false).canonicalize()?, source.canonicalize()?);
    let proxy = probe(m.source(true))?;
    assert_eq!((proxy.width, proxy.height), (1280, 720));
    assert!(m.flags.contains("silent") && m.flags.contains("out_of_focus"));
    assert!(Path::new(&m.frames[0].path).exists());
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=key_frame",
            "-of",
            "json",
        ])
        .arg(m.source(true))
        .output()?;
    let frames = serde_json::from_slice::<serde_json::Value>(&output.stdout)?;
    let frames = frames["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 6);
    assert!(frames.iter().all(|f| f["key_frame"] == 1));
    Ok(())
}
