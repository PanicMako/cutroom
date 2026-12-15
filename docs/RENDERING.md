# Local project and render pipeline

Run `just fixtures`, then `just e2e` to make and verify a five-version example.
For a different shoot, use

```sh
cargo run --release -p cutroom-cli -- run --in /path/to/media --versions 5 --agent rules --out /path/to/output
```

The output folder must be outside the input folder. Each invocation reserves a fresh
`.cutroom` folder so a retry cannot replace work in an earlier project. The outer
`report.json` points to the latest finished batch. Its media and editor paths are relative
to that project. Keep the project in place while editing. The editor media links and
the analysis cache can include absolute paths.

The batch importer copies local media and subtitle sidecars, including the optional
`script.md`. Folders named `style-ref`, `style-refs` and `style-references` are excluded.
The optional input `assets.json` can provide license and source information. Unspecified
rights are marked unverified. Generated material inherits its inputs' rights unless
an original effect has its own license.

- `plans/` holds validated storyboards. The renderer works only with approved plans.
- `craft/motion/` contains keyframed text, backing panels, editable compositions and
  transparent ProRes 4444 intermediates at each working resolution.
- `craft/sound/` contains project audio, generated tones and a 48 kHz Sound mix per cut.
  Video applies dialogue-driven ducking and delivery loudness normalization.
- `craft/film/` contains distinct preview and master timelines with separate voice, music,
  picture, graphic, logo and caption tracks. Preview jobs finish before the master pass.
- `craft/photo/` holds the selected timeline frames, overlay art and layered PSD covers.
- `renders/final/` contains H.264/AAC movies, SRT, WebVTT and 1280 × 720 PNG covers.
- `cargo xtask verify-outputs out/e2e` is an acceptance check for the prescribed five-story
  launch shoot. It expects a complete set of five strategies and three covers. It opens
  each editor timeline in a new process, checks media status and caption round trips,
  measures decoded frames, pacing and integrated loudness, and correlates the dialogue
  waveform with the source cuts to measure caption drift. Its 2 kHz comparison grid
  resolves 0.5 ms. A zero estimate is subject to that quantization.

The media brain and verifier need local FFmpeg and ffprobe executables on PATH.
The editor programs do all creative project construction and delivery exports.
See [upstream notes](UPSTREAM_NOTES.md) for pinned editor tools.
