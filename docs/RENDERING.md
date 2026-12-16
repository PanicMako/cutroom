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
- `craft/photo/` keeps the selected timeline frames. Video and Motion alone deliver flat
  PNG covers. Install Photo from **+ → Editors** before exporting for overlay art,
  editable text and layered PSDs. After adding Photo, export again to create those documents.
- `renders/final/` contains H.264/AAC movies, SRT, WebVTT and 1280 × 720 PNG covers.
- `cargo xtask verify-outputs out/e2e` is an acceptance check for the prescribed five-story
  launch shoot. It requires Photo, five strategies and three editable covers. It opens
  each editor timeline in a new process, checks media status and caption round trips,
  measures decoded frames, pacing and integrated loudness, and correlates the dialogue
  waveform with the source cuts to measure caption drift. Its 2 kHz comparison grid
  resolves 0.5 ms. A zero estimate is subject to that quantization.

The desktop package brings its own FFmpeg and ffprobe. Source builds need
both tools on PATH. Editor CLIs create native documents, render compositions,
mix tracks and deliver the final timelines. The worker also uses FFmpeg for
analysis, playback, preparing media, animation encoding and verification.
See [upstream notes](UPSTREAM_NOTES.md) for pinned editor tools.

## Review and export

The desktop starts in Simple mode. Switch to Pro to see enabled editors in
one switcher. The document button opens the project or available documents.
Use the adjacent version tabs to change cuts without switching workspaces.
**Menu → View → Appearance** or Cmd/Ctrl+, offers Dark and Light with a
separate accent and a **Reduce motion** setting. Cmd/Ctrl+Shift+L switches
the color mode. Enabled editors warm in the background and retain their
own document controls and colors.

Agent, Project and Activity can share a dock or occupy opposite sides.
Drag a tab to the other edge and drag a divider to change its width.
Double-click a tab to collapse the group. Choose **Menu → Window** to open
a panel or reset this workspace. Cmd/Ctrl+Shift+A toggles the agent panel.
Cmd/Ctrl+/ shows shortcuts. Cmd/Ctrl+Shift+O reaches Projects even while
the editor handles Cmd/Ctrl+O itself.

1. Drop a shoot or choose **Try demo**. Use the transcript search to find words
   inside clips. **Hide flagged** filters the view without deleting files.
2. In Brief, choose a platform and a preset. Brand kit accepts a local logo and
   a cube LUT. Hook lab renders a three-second audition. Script can assemble a
   draft from recorded lines. Give each missing line its own treatment.
3. Pick a storyboard row to see its scenes, titles and captions. On a narrower
   window use the version numbers above the current storyboard. **Earlier** and
   **Later** move a scene. **Reset version** removes that cut's pending edits.
   **Approve and preview** saves the storyboards and begins rendering. The
   first cut is playable while others finish.
4. Compare two cuts on a shared clock. Space toggles playback. Scrub to a
   moment and try “faster here”, “use another take” or “louder music”. History
   shows the affected fields. Cmd/Ctrl+Z undoes the selected version's last
   revision. Add Shift to redo. An unresolved comment can be retried.
5. **Mix and match** copies the opening beat, middle beats and ending beat from
   the versions you select. The middle supplies the music bed. Undo also works
   for a mix. **Pick** and **Reject** adjust the local My style profile.
6. Export defaults to the complete pack in the desktop app. The framing guide
   applies the first shot's camera transform to its source thumbnail. Play
   the finished movies to check the actual composite, titles and captions. **Save as template**
   keeps the structure, pacing, caption and brand choices. **Save series kit**
   locks the series look. Reuse them from **My templates** in another brief.
   A new script, changed source or interrupted planning pass requires fresh
   approval. The old files stay on disk.
7. **Show exports** and **Show publishing copy** open the finished cuts in
   Cutroom. Choose a cut and a format. Changing the format keeps your place.
   Click a chapter to seek to it. **Copy post** copies the title, description,
   hashtags and chapters exactly as saved in `post.txt`. **Show folder** opens
   the delivery folder in your file manager. Nothing is posted automatically.

For the same delivery from the CLI, add `--full-pack`. Optionally provide
`--brief /path/to/brief.json`. Explicit `--versions` takes precedence over the
saved count. The primary master lives under `renders/final/`. Additional
formats are grouped by aspect ratio. `renders/final/publish/v1/` contains
the title, description, chapters, hashtags and a combined post in plain text,
along with structured metadata. Every movie with captions has SRT and WebVTT
sidecars. Each edition has a matching editable timeline and a camera track
beside it.

Try one version of the branded sample with the included [launch brief](../templates/launch-brief.json).

```sh
target/release/cutroom-cli run --in fixtures/launch-demo --out out/brand-demo --agent rules --brief templates/launch-brief.json --versions 1
```

### Quick tools

Choose **Pro**, select an editor and open **Quick tools**. The timeline uses the current preview.
Click a shot or drag the playhead. **Space** plays the cut. Pick another
version from the menu above the picture. **Edit this moment** sends a note
for the current time and selected version. Try “faster here” and check History.

| Tool | A first edit |
|---|---|
| Video | **Scene** changes shot order and captions. **Picture** swaps a take, zoom or transition while keeping the dialogue. **Trim** shortens the scene to the playhead and moves the remaining layers with the cut. |
| Motion | Add a title, lower third or callout. Set its start and duration within the shot. |
| Photo | Choose one of three covers and **Pick frame**. Scrub to a frame, enter a headline and **Save cover**. The master pass rebuilds saved choices at delivery resolution. |
| Sound | Adjust dialogue, choose the music bed and set the gain reduction under speech. **Check levels** measures the rendered movie. |
| Vector | Add ovals or boxes, adjust size, fill, corners and layer order, then **Save artwork**. **Logo** adds the saved PNG to the brand kit. |
| Animation | Set **Start** and **End** positions by dragging, then choose the easing and length. **Use Vector layers** brings over your shapes. **Save scene** creates a native scene, poster and movie. |

For Video, Motion and Sound, choose **Apply changes** to update the plan and
render the revised preview. Switching tabs preserves drafts. Before exporting,
changing projects or quitting, review or discard the remaining drafts. The
saved artwork and scene folders keep earlier versions under `craft/vector`
and `craft/animation`. Editing in a full editor can add detail that the
quick controls cannot represent. Save and publish that document explicitly.

### Editing published files by hand

Choose **Full editor** for the asset you want to change. Video's **Timeline**,
Motion's **Compositions**, Photo's **Thumbnails (3)** and Sound's **Mix**
choose a document. Save in the editor first. Use the context row to update
the linked output.

- Video renders the saved timeline for the chosen resolution. Unchanged
  subtitle cues retain their original millisecond precision.
- Motion updates the selected composition and its linked movie.
- Photo publishes the chosen layered cover to the corresponding PNG.
- Sound updates the linked mix in the preview and every exported format.
  **Check levels** measures integrated loudness and sample peak on the movie.

Hand changes to preview timelines or graphics stay at preview resolution.
Make final adjustments on the master after exporting. Each aspect is a
separate document. Generating a fresh cut from a storyboard can replace a
hand-edited document. Earlier timelines and linked outputs are archived
under `renders/revisions/`, and older Sound sessions with their relative
media under `craft/sound/revisions/`. Consult `history.jsonl` for the paths.
Studio history restores planning decisions. Use the editor's own undo for
unpublished changes. Save before switching documents or closing an editor.

### Narration and languages

**Add narration** uses a recording of your own voice aligned from the start
of the cut. Confirm consent for the selected file. Choosing a different file
resets consent. The new edition keeps the original music and effects and
replaces dialogue. No voice is synthesized or cloned.

Build with `cargo build --release --workspace --features shell/translations`
to enable localized editions. Enter a language tag and review each translated
line, either by hand or using **Draft with agent**. The optional agent receives
caption text in cue order and the target language. The tool accepts a bounded text response. The
original cue times are fixed. An optional translated recording uses the same
consent control. The initial movie remains intact.

### Reproducing the checks

`just workspace-check` exercises all six quick tools, draft protection,
review notes and undo. It also checks that no full editors were launched.
`just edit-check` uses a fresh project and four editing modules. It saves
changes through their public adapters, checks the original documents and
backup records, hashes decoded frames and audio, then reopens the new movie.
`just e2e-full` also checks the agent comment, revision, undo, redo, mixed cut,
portable template, new shoot, publishing packs, framing, beat grid, cursor
smoothing and ducking automation. `cargo xtask verify-outputs out/e2e-full`
validates that delivery again without rendering it.
