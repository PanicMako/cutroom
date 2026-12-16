# Product

**Promise:** drop your files in and get finished videos out. Change anything by asking or by
hand, with real pro tools in the same window.

**Primary user:** someone who can't edit (founders, developers, small brands). **Secondary
user:** editors who want an AI assistant that does the first 80%.

## UI

### Application toolbar

The Cutroom mark and Menu lead into one segmented switcher. Studio and enabled
editor workspaces share the same rail, with the add control at its end. The
active segment uses a solid accent. Cmd/Ctrl+1…9 follows the workspace order.
The document name, version tabs and unsaved indicator sit beside the switcher.
The agent picker, Appearance, panel control and Export stay at the right.
Use the yellow window button on macOS, Cmd/Ctrl+M or **Menu → Window → Minimize**
to put the whole studio away. Rendering and indexing continue in the background.

### Context row

In Studio the row follows Drop → Brief → Versions → Review → Export. In an
editor it offers document choices and actions for the active tool. Use
**Menu → Window** to show and position Agent, Project and Activity. Drag tabs
to either side, resize from the divider or double-click a tab to collapse its
group. Each workspace remembers its own layout. [Design](DESIGN.md) defines
the dimensions, states and visual references.

### Agent panel (docked, collapsible)
Choose **Codex**, **Claude Code** or another installed [ACP adapter](AGENTS_ACP.md).
Use **Check connection** to verify the adapter before choosing **Select**. Installing
an adapter or opening a project leaves the current permission to share text unchanged.
**Offline auto-edit (no AI)** uses local rules and needs no sign-in.

Chat follows the selected cut between workspaces. Type a question or request an
edit, then press Enter. Shift+Enter adds a line. The panel shows the current version
and playhead, streaming replies and tool progress. Use **Pause** or **Stop** during
a task. Review each proposed chat edit and choose **Allow once** or **Decline**.
**Live** opens the real Video timeline in the same window. Chat uses its current
playhead and selection. The edited document remains unsaved for review.

### Simple / Pro switch
Simple starts with the guided Studio flow. Pro reveals the full switcher. Both modes
keep the same project, appearance, toolbar, panels and export action.

## Studio flow

### 1. Drop
- A drop target, file and folder buttons, a sample and recent projects. Show import progress during indexing.
- Auto bins: Talking head, B-roll, Screen recordings, Music, Logos and graphics, Photos.
- Flags: shaky, out of focus, clipped audio, silent, duplicate or near-duplicate. One-click "hide flagged".
- Searchable transcript across all clips, which also searches speech inside B-roll.
- If a script is given, a **missing shots** list: "Line 4 has no footage → Shoot it / Make a
  motion graphic / Skip".

### 2. Brief
A few chips, not a form: platform (YouTube, Reels/Shorts/TikTok, LinkedIn, X, product page),
length, tone, audience, goal (launch, explain, sell, recap).
- **Templates:** built-in (Product launch, Reel, YouTube explainer, Testimonial, Podcast
  clip, Changelog update) plus the user's own ("Save as template" on any finished edit saves
  its structure, pacing, look and caption style).
- **Brand kit:** logo, fonts, colors, caption style, intro/outro, LUT, music mood. Applies everywhere.
- **Style references (Style Library):** pick cards, a strength slider (hint → match closely),
  and blends ("60% A, 40% B"). See `STYLE_LIBRARY.md`.
- **Script:** optional. "Write one for me from the footage" is an option.
- **Hook lab:** generate 5 to 10 opening 3-second hooks to pick from before the full edit.

### 3. Versions
- Default 5, user-adjustable from 1 to 10. Each version is a *different idea*: hook-first fast cut, story
  arc, problem→solution demo, 15 s teaser, style-matched. Each row shows a one-line
  rationale, its duration and a thumbnail strip.
- **Storyboard first:** editable beat rows with keyframes and captions. The user approves or edits,
  and only then does the full preview render.
- Previews render at low res first and update progressively.

### 4. Review
- Side-by-side comparison with synced scrubbing.
- **Comment on a moment:** "faster here", "use the other take", "louder music". Each
  comment becomes an agent task and is resolved with a diff of what changed.
- **Mix and match:** "hook from v2, middle from v1, ending from v4".
- **History:** every agent and user change, with undo and redo per change.
- "Open in Video" jumps to that exact moment in FilmCraft.

### 5. Export (one click, a full pack)
- Aspect ratios 16:9, 9:16 and 1:1, with subject-aware reframing.
- Loudness presets per platform (e.g. −14 LUFS streaming), using FilmCraft's BS.1770/R128 meters.
- Captions burned in and as an SRT/VTT file. 3 thumbnails from PhotoCraft. Title, description,
  hashtags and chapters.
- Optional translated captions and dubbing (behind a feature flag).

## Extra features (all in scope; stub with clear TODOs if time runs short)
- **Screen-recording polish:** auto-zoom on clicks, smoothed cursor, hidden desktop clutter,
  speed ramps through typing. A priority for developer-tool launches.
- **Beat-synced cuts and auto-ducking.**
- **Missing-shot generation:** motion graphics built in EffectCraft from the script line
  (editable later), or a placeholder card.
- **Series kits:** lock intro, captions, grade and pacing across episodes.
- **Taste profile:** picks, rejections and comments adjust the user's personal StyleCard over time.
- **Proxies:** automatic for footage above 1080p. Originals are used only on export.
- **Own-channel learning (optional and later):** import the user's *own* analytics export
  (CSV) to find drop-off points and inform hooks. No scraping.
- **Voice:** a narration voice only from the user's own recording, with a consent checkbox.

## Copy rules
Sentence case, verb-first buttons, no "successfully", no "please". Errors say what happened
and what to do.
