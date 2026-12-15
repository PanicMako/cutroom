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
