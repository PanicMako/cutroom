//! Exercise local recognition explicitly, even for a recording that already has an SRT.
use media_brain::Transcriber;
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("Choose an audio or video file."))?;
    let model = args.next().unwrap_or_else(|| "base.en".into());
    let words = Transcriber::new(&model)
        .with_language(args.next().as_deref())?
        .transcribe(std::path::Path::new(&path))?;
    anyhow::ensure!(
        !words.is_empty(),
        "No speech was detected. Check the audio channel."
    );
    println!("{}", serde_json::to_string_pretty(&words)?);
    Ok(())
}
