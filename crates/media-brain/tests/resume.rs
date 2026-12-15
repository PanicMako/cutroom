use anyhow::Result;
use media_brain::{Index, Options};
use std::{fs, path::PathBuf, sync::Mutex};

#[test]
fn interrupted_scans_preserve_last_complete_index_and_recover() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let inputs = temp.path().join("source");
    fs::create_dir(&inputs)?;
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/launch-demo");
    fs::copy(fixtures.join("orbit.mp4"), inputs.join("orbit.mp4"))?;
    let mut db = Index::open(&temp.path().join("session"))?;
    let initial = db.scan(&inputs, &Options::default(), |_| {})?;
    fs::write(inputs.join("broken.mov"), "not a movie")?;
    assert!(db.scan(&inputs, &Options::default(), |_| {}).is_err());
    let old = db.load()?;
    assert_eq!(old.media.len(), 1);
    assert_eq!(old.media[0].sha256, initial.media[0].sha256);
    fs::remove_file(inputs.join("broken.mov"))?;
    fs::copy(inputs.join("orbit.mp4"), inputs.join("duplicate.mp4"))?;
    let hits = Mutex::new(0);
    let recovered = db.scan(&inputs, &Options::default(), |p| {
        if p.cached {
            *hits.lock().unwrap() += 1;
        }
    })?;
    assert_eq!(*hits.lock().unwrap(), 2);
    assert_eq!(
        recovered
            .media
            .iter()
            .filter(|m| m.flags.contains("duplicate"))
            .count(),
        1
    );
    fs::remove_file(&old.media[0].frames[0].path)?;
    let regenerated = db.scan(&inputs, &Options::default(), |_| {})?;
    assert!(regenerated.media[0].frames[0].path.is_file());
    Ok(())
}
