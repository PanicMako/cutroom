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
Use a socket path in a private, short-lived directory on macOS and a per-session
namespaced address where supported. The same read-only MCP requests are handled over
stdio by `target/debug/cutroom-index --project out/review.cutroom`.
The database is switched to the new set of files in a transaction. Unfinished scans
retain complete file analyses in the cache. A changed SRT or model invalidates the
affected record. Keep the index separate from the input directory.

A same-stem SRT or WebVTT has priority for supplied transcripts and known synthetic
speech. Otherwise speech recognition runs locally, with 30-second working buffers.
The first use downloads the requested checksummed Whisper weights to application
data. Use `--model base.en` (default), `tiny.en`, `small.en`, multilingual `base`
or a local path. The macOS build enables Metal. CUDA is opt-in. The
`--no-default-features` build requires sidecars for speech.

Search combines FTS5 and cosine search over 384-dimensional sqlite-vec entries.
Offline builds use hashed word and character n-gram counts. To use the
optional local BGE encoder, build with `--features semantic` and supply
`--semantic` when indexing. Model weights are retrieved by FastEmbed on first use.
Use the same feature when serving a semantic index. No footage goes to a model host.

Bins, salient regions, camera shake and mouse clicks are estimates. Short or sparse
speech, patterned props and silent UI captures can confuse the heuristics. Shot
times are converted from decoded frame numbers using the average frame rate.
Variable-frame-rate originals can therefore drift. The style analyzer calls the
read-only measurements directly, bypassing keyframe extraction and SQLite.
