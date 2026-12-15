use media_brain::{analyze_audio, analyze_visual, probe};
fn main() -> anyhow::Result<()> {
    for name in std::env::args().skip(1) {
        let path = std::path::Path::new(&name);
        let probe = probe(path)?;
        println!("{}", path.file_name().unwrap().to_string_lossy());
        if probe.video_codec.is_some() {
            let v = analyze_visual(path, &probe)?;
            println!(
                "cuts {:?} shake {:.3} edge {:.3} skin {:.3} sharp {:.1} static {:.4} text {:.2} hash {:x} clicks {:?} cursor {}",
                v.cuts,
                v.shake,
                v.edge_density,
                v.skin_fraction,
                v.sharpness,
                v.static_fraction,
                v.text_fraction,
                v.hash,
                v.clicks.iter().map(|x| x.at).collect::<Vec<_>>(),
                v.cursor.len()
            );
        }
        if probe.audio_codec.is_some() {
            let a = analyze_audio(path, probe.channels)?;
            println!(
                "beats {} {:?} music {} lufs {:?} peak {:.3} clips {:?}",
                a.beats.len(),
                a.beats.iter().take(5).collect::<Vec<_>>(),
                a.music_like,
                a.lufs,
                a.peak,
                a.clipping
            );
        }
    }
    Ok(())
}
