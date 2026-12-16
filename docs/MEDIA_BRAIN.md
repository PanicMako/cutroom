# Media brain

A separate background process (`cutroom-brain`) that turns footage into something an agent can
reason about. Agents can't watch video, so this index is what they work from.

## Pipeline per file (parallel, resumable, cached by content hash)
1. **Probe**: container, codecs, duration, fps, resolution, rotation, audio channels.
2. **Proxy**: if the source is above 1080p, or uses a codec that's slow to decode, make a 720p
   intra-frame proxy (through FilmCraft or EffectCraft export, or ffmpeg if present).
3. **Audio analysis**: loudness (BS.1770), silence spans, clipping spans, onset and beat times
   (`aubio-rs` or a pure-Rust onset detector), music vs speech classification.
4. **Transcript**: `whisper-rs` with word timestamps. The model is downloaded on first use
   (default `base.en`, configurable; multilingual optional). Metal on macOS, CUDA if available.
5. **Shots**: histogram and edge-change detection with adaptive thresholds → shot boundaries.
6. **Keyframes**: 1 per shot plus 1 every 3 s, as small JPEGs in `index/frames/`.
7. **Quality flags**: shake (frame-to-frame global motion variance), blur (variance of
   Laplacian), clipped audio, long silence, near-duplicate (perceptual hash plus transcript
   similarity).
8. **Bin classification**: talking head (face present plus speech), screen recording (UI-like
   edges, a cursor, static regions), B-roll, music, logo or graphic, photo. Use heuristics
   first. Agent vision refinement is optional.
9. **Descriptions** (optional): if the chosen agent supports images, it describes keyframes
   in batches, and the results are cached in the index.
10. **Embeddings**: text embeddings of transcript chunks and descriptions (a local small model
    through `fastembed` or `candle`; feature-flagged) into `sqlite-vec`.

## Storage
`index.sqlite` holds the tables `media`, `shots`, `words` (FTS5), `segments`, `flags`, `beats`,
`frames`, `descriptions`, `embeddings` and `script_lines` (with coverage links).

## MCP tools (`cutroom-index`)
`search(query, kinds?)`, `get_transcript(media_id, range?)`, `list_shots(media_id)`,
`get_flags(media_id?)`, `get_beats(media_id)`, `get_keyframes(media_id, every?)`,
`script_coverage()`, `summary()` (a compact project digest that fits the agent's context).

## Running the local implementation

Build with `cargo build -p media-brain --bins`. Run
`target/debug/cutroom-brain --project out/review.cutroom --in fixtures/launch-demo`
to index a folder and receive one JSON progress event per file. Supplying `--socket`
keeps a daemon available after the scan, or opens an existing index without scanning.
Use an absolute socket path in a private, short-lived directory on macOS and a per-session
namespaced address on Linux and Windows. The Mac app creates a separate owner-only
directory under `/tmp` for each indexer and agent relay. This keeps paths short even
if the user's temporary directory is deeply nested. The same read-only MCP requests are handled over
stdio by `target/debug/cutroom-index --project out/review.cutroom`.
The database is switched to the new set of files in a transaction. Unfinished scans
retain complete file analyses in the cache. A changed SRT or model invalidates the
affected record. Keep the index separate from the input directory.

## Local transcription

Select **Speech** on Drop or in Appearance before starting an edit. Each project
keeps its own choice in `speech.json`. Changing the default leaves an open project,
its search results and existing captions intact. For a new pass in a different
language, import the original shoot into a new project.

| Desktop | CLI option for `cutroom-cli run` | First use without subtitles |
|---|---|---|
| English | `--speech english` | Whisper `base.en`, about 148 MB |
| Hindi | `--speech hindi` | Whisper `small-q5_1`, about 190 MB, with Hindi language and Devanagari hints |
| Auto-detect | `--speech multilingual` | Multilingual `base`, about 148 MB |
| Subtitles only | `--speech sidecars` | No model download. Clips without subtitles remain uncaptioned. |

A matching SRT or WebVTT file takes priority in every mode. Place `सफर.srt`
next to `सफर.mp4`, for example. Word times from a subtitle file are distributed
across each cue. Automatic recognition can miss names, switch scripts or
misinterpret mixed-language speech. Check the result before approving the
storyboard. The Hindi option was tested on a short synthetic example, which
produced Devanagari with several word errors. No accuracy guarantee is implied.

On minimal Linux desktops install a system font for your script. The Ubuntu
package recommends `fonts-noto-core`, which includes Noto Sans Devanagari.
AppImage and Flatpak users can install it on the host before opening Studio.

Recognition uses 30-second working buffers. Only the model request goes to
the download host. Model files are verified by SHA-256 and cached in app data.
The macOS build enables Metal with a CPU fallback. CUDA is opt-in. The
`--no-default-features` build requires sidecars for speech. The standalone
daemon also accepts `--model` with `base.en`, `tiny.en`, `small.en`, `base`,
`small-q5_1` or a local model path, and `--language hi` with a multilingual
model. A project cannot select an arbitrary model path.

The analysis cache includes the language and model. The index upgrades the old
word tokenizer in a transaction, retaining word timing. Combining marks matter
in search, so Hindi words such as का and की remain distinct.

Search combines FTS5 and cosine search over 384-dimensional sqlite-vec entries.
Offline builds use hashed word and character n-gram counts. To use the
optional local BGE encoder, build with `--features semantic` and supply
`--semantic` when indexing. Model weights are retrieved by FastEmbed on first use.
Use the same feature when serving a semantic index. No footage goes to a model host.

The decoder pairs each picture with its presentation timestamp. Proxies preserve
the source cadence. This keeps shot boundaries, cursor and subject tracks, style
pacing and sampled thumbnails aligned when a phone or a screen recorder changes
frame rate. Older indexes use the original average-rate estimate until the next
scan. That scan creates a separate timestamped proxy and thumbnail cache so a
failed scan leaves the earlier project playable.

Bins, salient regions, camera shake and mouse clicks are estimates. Short or sparse
speech, patterned props and silent UI captures can confuse the heuristics. The
style analyzer calls the read-only measurements directly, bypassing keyframe
extraction and SQLite.
