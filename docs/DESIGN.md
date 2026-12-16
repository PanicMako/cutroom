# Cutroom interface specification

One project occupies the window. The user can compare two edits, correct one in Video and return to the same time in Review. The project, version, playhead and visible task progress anchor that round trip. The shell owns navigation and the boundaries of the workspace. The professional editors own the pixels and interactions within their panes.

## Primary references

Research reviewed 16 December 2026. [Review excerpts](screenshots/review/references/) are for interface criticism. They stay out of installers, demonstration media, style metrics and user projects. Measurements below use logical points unless an image pixel count is specified.

| Evidence | Observation and decision |
|---|---|
| Designer 2 [visual reference](https://affinity.help/designer2/en-US.lproj/pages/Workspace/interface.html), [persona toolbar](https://affinity.help/designer2/en-US.lproj/pages/Workspace/personaToolbar.html), [switching](https://affinity.help/designer2/en-US.lproj/pages/Introduction/switchingPersonas.html) | The compact group at upper left changes Designer, Pixel and Export tools, menus and panels. The document stays put. In the 2560 × 1440 Draw and Pixel references the canvas begins at the same height. Keep the two top bands stable. |
| Photo 2 [visual reference](https://affinity.help/photo2/en-US.lproj/pages/Workspace/interface.html) and [personas](https://affinity.help/photo2/en-US.lproj/pages/Introduction/about_Personas.html) | A small vertical strip gives access to tools. The histogram above Layers and the navigator beneath it use separate tab groups. Develop and Liquify are distinct tasks. Make the current editing context explicit and preserve the way back. |
| Publisher 2 [visual reference](https://affinity.help/publisher2/en-US.lproj/pages/Workspace/interface.html) and [StudioLink personas](https://affinity.help/publisher2/en-US.lproj/pages/Introduction/about_Personas.html) | Pages sits by the left rail, text and colour at right. Linked Photo and Designer depend on installation. List available editors up top, put optional downloads one click away and preserve project references when a module is absent. |
| [Toolbar](https://affinity.help/designer2/en-US.lproj/pages/Workspace/toolbar.html), [context toolbar](https://affinity.help/designer2/en-US.lproj/pages/Workspace/contextBar.html), [tools](https://affinity.help/designer2/en-US.lproj/pages/Workspace/customizingToolsPanel.html), [workspace and presets](https://affinity.help/designer2/en-US.lproj/pages/Workspace/customizingWorkspace.html) | Common commands are grouped above the selection-specific options. Dragging a panel label indicates the landing site. Double-clicking an active label collapses its group. Save each persona’s layout. Provide a checked Window menu and a reset command so a hidden panel is recoverable. Confine docking to the window. |
| [Settings](https://affinity.help/designer2/en-US.lproj/pages/Workspace/preferences.html), [new document](https://affinity.help/designer2/en-US.lproj/pages/GetStarted/NewDocument.html), [export](https://affinity.help/designer2/en-US.lproj/pages/ShareSavePrint/export.html) | V2 offers mono and colour icon styles and a tooltip delay. New, Open, templates and recents are identifiable starting points. Export puts a preview alongside presets and hides precision options until needed. Use a single visible default action, terse tooltips with a shortcut and an export preview next to framing choices. |
| [2025 launch, images and demos](https://www.canva.com/newsroom/news/all-new-affinity/), [unified product](https://www.affinity.studio/), [workspace lesson](https://www.affinity.studio/blog/switching-to-affinity-lesson-1-where-everything-is-in-affinity), [first lesson](https://www.affinity.studio/blog/affinity-essentials-lesson-1-welcome-to-affinity) | The 3840 × 2160 Layout and Pixel press images show a shared recessed group, glyph plus name and just one filled segment. A single file follows the user across studios. The small export popover keeps the selected artwork visible. Use a common accent and stable icon silhouettes. The lesson outlines connect tool discovery to a real task. Start with importing an actual clip. |

V2 reference crops come from [Draw](https://affinity.help/designer2/shared/interface/draw.jpg), [Photo](https://affinity.help/photo2/shared/interface/photo_original.jpg) and [Publisher](https://affinity.help/publisher2/shared/interface/publisher.jpg). Their JPEGs repeatedly measure near #363636, #303030 and #202020 in chrome. The [Layout](https://content-management-files.canva.com/514266b7-eb30-46bb-9cee-59cee30ad5b2/AllNewAffinityLayoutStudio.png) and [export](https://content-management-files.canva.com/e85f8bf2-62d0-4c00-8bdc-f43ea74f4112/ExportAffinityfilestoCanva.png) excerpts show slightly lighter #404040 and #464646 surfaces. Tiny lines and dividers align to a physical pixel. V2 has coloured tools as well as monochrome options. The unified group simplifies the silhouettes and reserves the strongest contrast for selection.

The release page includes an [introduction](https://www.youtube.com/watch?v=xy2ajS-qpdM), vector, customization and performance demonstrations. I used the publisher’s written descriptions, lesson notes and stills. No platform videos were downloaded. The evidence supports immediate tool changes and direct manipulation. It supplies no measured easing curves, playback timings or definitive typeface. The motion values and font choices below are Cutroom specifications.

### What to avoid

- [Rod Lawton’s Photo 2 review](https://www.lifeafterphotoshop.com/affinity-photo-2-review/) identifies the expertise and vocabulary required to get started despite the familiar three-column workspace. Label Studio steps with plain verbs, explain missing inputs and keep every advanced setting reachable.
- [Launch-week user feedback](https://www.reddit.com/r/Affinity/comments/1ol9512/affinity_by_canva_first_impresion_and_your/) surfaced complaints about oversized controls and uneven settings spacing alongside praise for the combined app. Treat this as qualitative feedback. Use the same field heights and aligned value column in preferences and editing.
- [Nielsen’s usability heuristics](https://www.nngroup.com/articles/ten-usability-heuristics/) support visible progress, recovery, user control and recognition. Show what a destructive action affects. Make undo, cancel and shortcuts easy to find.
- [DaVinci Resolve](https://www.blackmagicdesign.com/products/davinciresolve) separates media, fast cuts, precision editing, effects, sound and delivery by task. Borrow predictable placement and role labels. [Final Cut Pro](https://support.apple.com/en-gb/guide/final-cut-pro/ver92bd100a/mac) keeps browsing, viewing and the bottom timeline in a stable relationship, with a second viewer for comparisons. Align both Review viewers to one transport and keep audio lanes distinguishable by label as well as colour.

## Pinned desktop study

The source paths below are relative to `third_party/<repository>/`. I compared each capture with its theme, icon implementation, design notes and available `docs/ui-parity.md`. The first five use `crates/ui-egui/src/theme.rs`. Animation uses `src/theme.rs`, `src/icons.rs` and `docs/ui-guidelines.md`. Photo’s `docs/ui-design.md` distinguishes the desired 12 pt inset and 8 pt row gap from today’s 8 and 4 pt compact defaults. The pinned binaries differ in their defaults.

| Editor and capture | Palette, type, spacing and controls |
|---|---|
| [Video](screenshots/review/references/video.webp) · v0.21.1 | #000000 gutters, #1D1D1D panels, #303030 rules, #0E0E0E fields, #D1D1D1 / #B0B0B0 text, #2F6BDF accent, #5794EC focus. 32 tabs, 4 gap, 6 × 4 spacing, 0 / 4 corners. Inter 12, small 11, heading 15, menu 13, mono 12. Original 16-grid vector tools. 120 ms motion. Narrow source and property stacks around the monitor, timeline and levels below. |
| [Motion](screenshots/review/references/motion.webp) · v0.26.0 | #121212 gutters, #1F1F1F header, #232323 panels, #171717 fields, #C8C8C8 / #9A9A9A text, #2D8CEB accent. 30 tabs, 4 gap, 6 × 4 spacing, 3 / 6 corners. 12 body and mono, 11 small, 15 heading. Recolourable 16-grid vector paths. 100 ms motion. Project and preview stacks flank composition, timeline below. |
| [Photo](screenshots/review/references/photo.webp) · v0.24.6 | Pro Medium starts at #535353, #424242 dock, #454545 field, #282828 pasteboard, #EEEEEE / #D4D4D4 text, #378EF0 accent. Pro uses #323232. 3 / 4 / 6 radii, 24 controls, 4 row gap, 8 × 6 item spacing, 350 ms hints. Inter 12, small 10.5, semibold 15, mono 12. Lucide plus dedicated tool SVGs. Tool groups left, swatches, properties and layers stacked at right. |
| [Sound](screenshots/review/references/sound.webp) · v0.21.0 | #1E1E1E window, #252526 panels, #2C2C2D alternate, #0E0E0E border, #D6D6D6 / #969698 text, #4084C4 accent, #68DC78 counters on #040404. 6 × 4 spacing, 6 × 2 button pad, 4 menus, 6 windows. Frequent 10–11 labels, 11 and 13 mono, procedural path icons. Transport groups, time and tracks are stronger than empty space. |
| [Vector](screenshots/review/references/vector.webp) · v0.25.3 | Modern Medium Dark resolves in the pinned shared theme at `22334cf`. #1B1F27 ground, #272C36 chrome, #39404D controls, #1A1E26 inset, #E4E9F1 / #C7CCD4 text, #F06A52 focus. 12 / 11.5 / 10.5 type, 10 panel inset, 5 gap, 26 fields, 24 buttons, 4 / 5 / 8 / 10 corners, 33 tabs, 310 dock. 16 glyphs on 38 rail, 1/16 stroke plus Lucide. |
| [Animation](screenshots/review/references/animation.webp) · v0.3.0 | #131316 chrome, #1B1B1F panels, #222227 alternate, #EEEEF0 text, #2E66F0 accent. 13 body, 12.5 heading, 12 label, 11 caption, 10 / 12 / 14.5 mono. 8 × 6 spacing, 10 × 5 pad, 28 targets, 36 tool with 18 icon in source (the guide says 40). 0 / 3 / 6 / 10 radii. Lucide and matching paths. Stage over timeline, properties and library at right. |

Only the shell uses the new tokens. Give the embedded viewport a flush, neutral edge. Preserve each running editor’s native controls, selections, names and preferences. Keep third-party identity out of shell chrome, application imagery and onboarding. Use contributor credits in About.

## Tokens

Use sRGB with opaque surfaces. Elevation comes from tone and a single divider. Keep the footage, artwork and waveform dominant. The same scale applies in guided and advanced workflows.

| Role | Dark, default | Light |
|---|---|---|
| Ground / rail | #161719 / #1C1D20 | #D9DBDF / #E6E8EB |
| Panel / raised | #232427 / #2C2D31 | #F4F5F7 / #FFFFFF |
| Field / monitor surround | #191A1D / #101114 | #FFFFFF / #242528 |
| Divider / control outline | #383A3F / #50535A | #CFD2D8 / #A5AAB2 |
| Hover / pressed | #35373C / #41444B | #E1E4E9 / #CDD2DB |
| Primary / secondary / caption | #F1F2F4 / #C4C7CE / #ADB1BB | #191B20 / #40454F / #505761 |
| Disabled | #828690 | #777E89 |
| Warning / error / complete | #FFD18A / #FF9997 / #83DDB5 | #824A00 / #AB232F / #076344 |
| On accent | #0A111D | #FFFFFF |

Accent choices affect the current segment, primary action, selected text, focus, progress and active tool. Surfaces stay neutral. Use Blue (#85B7FF / #2059B7), Teal (#69D6C4 / #006B60), Violet (#BDA5FF / #6941C4), Amber (#F2BC6C / #8A4D05) or Rose (#FFA2B6 / #A52851). Blue is the default. Mix 16% of the accent into panel for selected rows and add a 2 pt leading line. Never rely on colour alone. Require 4.5:1 for normal text, 3:1 for focus and meaningful icons.

- **Type.** Inter 440 regular, 650 semibold, bundled with its OFL notice. 11/16 captions, 12/16 controls and metadata, 13/20 body and menus, 14/20 section titles, 16/24 dialog titles, 20/28 first-run title. Use egui’s bundled Hack at 11/16 for scales and 12/16 for time, sizes and numeric fields. Align digits on the right. Keep Indic fallback coverage for filenames, titles and captions.
- **Grid.** Base 4 pt. Inline gap 4, related controls 8, panel inset 12, dialog inset 16, major breaks 24. Controls 24 or 28 high. Primary actions 28 or 32. Toolbar 44, context 36, panel tabs 32, status 24, tool rail 40, tool target 32. Side inspector starts at 288 with 232–480 limits. Shrink the least important content first. Truncate long names with a full tooltip. Use overflow menus or scrolling before clipping a command.
- **Shape.** Tile panels flush with 0 radius. Use 3 for list selections, 4 for fields and controls, 6 for the active segment and menus, 8 for its shared well and 10 for a dialog. A single 1-physical-pixel separator divides adjacent panels. Control stroke 1 pt, visible keyboard focus 2 pt. Level 0 flat work surface, 1 menu with 0/3/10 black 24% shadow, 2 modal with 0/8/24 black 30% and a 40% black scrim. No gloss or ornamental gradients.
- **Motion.** Interpolate hover and selection colour over 120 ms using `1−(1−t)³`. Fade overlays over 140 ms. Expand and collapse panels over 180 ms with smoothstep `t²(3−2t)`. Reverse from the current value. Apply pressed, keyboard focus, timeline seeking, drag and switching immediately. Animate feedback independently of hit tests. Respect reduced motion by snapping. Stop repainting at rest.
- **Icons.** [Lucide 0.468.0](https://lucide.dev/license), [source and licensing](../assets.json), ISC and the MIT notice for Feather portions. A single family for shell controls. Use round caps and joins, 2 per 24-unit grid, 16 pt default, 18 rail and 14 secondary. Glyphs inherit text colour. Use `panels-top-left`, `film`, `spline`, `image`, `audio-lines`, `pen-tool` and `clapperboard` in persona order. Only the Cutroom product mark is independent. Give every icon button an accessible action name.

## Component inventory and behavior

| Component | Contract |
|---|---|
| Toolbar and persona switcher | Product mark and real menu, one inset segmented group with icon and label per enabled persona, add control at its end, document tabs, agent selector and Export. A selected segment is solid. Keep its label at narrow widths, then condense inactive labels to named icons. Hide disabled modules. Cmd/Ctrl+1…9 follows visible order. |
| Document tabs | Keep active version, filename, unsaved indicator and a way to open another document. Distinguish switching the document from changing the tool for the current one. Show a close action only where it is safe. |
| Context toolbar | Guided steps in Studio. Else show the active tool, selection and relevant actions. Leave tool-specific controls inside native panes where already present. No secondary application launcher. |
| Tool column | Group selection, editing, text, view and inspector controls with 8 pt breaks. One active tool. Keyboard equivalents appear on hover. Use the existing embedded rail when the editor supplies one. |
| Dockable panel and tabs | Drag the header to an indicated edge or use the panel menu. Resize from a 6 pt hit band. Active tab has a short rule and semibold text. Double-click to collapse. Save visibility, side, group and widths per persona. Clamp after display changes. Provide menu commands for both docking and reset. |
| Buttons | Default flat raised fill or unfilled toolbar target. Hover brightens, pressed deepens, keyboard focus adds a ring, selected stays filled with a checked accessible state. Disabled buttons ignore activation and explain the reason. Pending reserves label width and shows progress. Destructive actions use explicit verbs, scope, confirmation and a safe default. |
| Fields, sliders and dropdowns | Label left, value right. Inset, focus ring, selection, caret and IME composition remain visible. Invalid entries keep their text with an inline correction. Slider has a numeric value and keyboard steps. Dropdown repeats selection with a check. Escape restores the previous value. |
| Menus and tooltips | File, Edit, View, Window and Help expose real commands, availability, checkmarks and shortcuts. Support Escape and keyboard traversal. Shortcut overlay lists current bindings. After 350 ms show verb, object and shortcut. No tooltip should cover its target. |
| Timeline and inspector rows | Use a dark viewer matte in both modes, common ruler, labelled lanes, contrasting playhead, readable in/out values and drag feedback. Inspector aligns values to one column, groups related settings with disclosure rows. Preserve time through edits and comparisons. |
| Dialogs | One focused layer within the window. Compact header, scrollable body and fixed actions. Keep keyboard focus inside, restore it on return. Escape cancels. Use owned sheets for native file selection. |
| Toasts and progress | Brief, quiet confirmation in status area. Keep errors until acted on. Say what happened and what to do. Report a real fraction or an indeterminate activity, stage, item name, retry and Stop when possible. |
| Agent and approvals | Dock conversation, scope, streamed response and concise tool activity together. Composer remains visible. Enter sends, Shift+Enter adds a line. Show proposed destructive changes and affected documents before approval. Pause, Stop and history remain accessible. |
| Empty and loading | Give a next action and a short reason in the work area. Show recents or available tools where useful. Keep the workspace geometry during a wait. Restore focus on recovery. Avoid splash artwork and oversized cards. |

## Wireframes

Each line represents a region, not literal spacing. Rows marked “editor” describe the existing native content. At 1440 × 900 the workspace has two shell rows and a status line around the largest possible pane. At narrow sizes controls condense, secondary panels collapse and all destinations remain reachable.

### First launch

```text
Cutroom  Menu   [Studio | Video | Motion | +]     Untitled      Set up agent   Export
Drop          Brief          Versions          Review          Export
────────────────────────────────────────────────────────────────────────────────────
Recent projects      │  Start an edit                        │  Project location
Open project         │  Drop clips or a folder here          │  Save to   [Choose]
                     │  [Add files]  Add folder              │  Agent     [Choose]
                     │  Original files stay on this device.  │  Offline auto-edit
────────────────────────────────────────────────────────────────────────────────────
Ready                                                           Keyboard shortcuts
```

### Studio · Drop → Brief → Versions → Review → Export

```text
Menu   [Studio | Video | Motion | … | +]     Launch  /  v2        Agent ▾    Export
[Drop]        Brief          Versions          Review          Export
────────────────────────────────────────────────────────────────────────────────────
Drop      Bins          │ Search clips or speech     Hide flagged │ Selected clip
          All clips     │ Clip              Duration    Quality   │ Transcript
          Speaking      │ intro.mov         00:13.20    Clear     │ Missing shots
          Music         │ desk.mov          00:04.12    Shaky     │ [Write brief]
Brief     Templates     │ Platform   Length   Tone   Audience     │ Style / brand
          Series        │ Purpose    Script   Opening             │ [Plan versions]
Versions  v1 … v5       │ v2   00:27  Hook first   Rationale      │ Storyboard
          Make another  │ [frame][frame][frame][frame]            │ [Approve cuts]
Review    v2 / v4       │ Viewer A         │ Viewer B              │ At 00:04  [Send]
          Mix versions  │ Play  ──────◆────────────────  00:04     │ Notes / History
Export    Pack          │ Frame preview     Size and placement    │ Formats / audio
          Previous      │ Title   Captions   Covers   Location    │ [Export pack]
────────────────────────────────────────────────────────────────────────────────────
Indexing   8 of 12   ━━━━━━━━━━━───────   Stop                 Saved    00:04 / 00:27
```

### Editor workspaces

```text
[Video]      v2.fcproj      Cut / trim • captions • publish            Agent ▾
Sources        │ Program and transport                  │ Properties   │ Agent
Tools          │ Video 1  ─────◆────────────           │ Levels       │
Media          │ Audio 1  ▂▆▃▇▅▁▂▆▁▇▂▁▃▅              │              │

[Motion]     title.ecproj   Composition • brand • preview             Agent ▾
Project        │ Composition                             │ Preview      │ Agent
Effects        │                                         │ Properties   │
Layers         │ Keyframes  ◇──────────◇────────◇        │ Align        │

[Photo]      cover.psd      Cover 2 • apply brand • publish           Agent ▾
Tools          │ Image on pasteboard                     │ Colour       │ Agent
               │                                         │ Adjustments  │
               │ Zoom / image size                       │ Layers       │

[Sound]      mix.scraft     Dialogue • music • levels                 Agent ▾
Mode           │ Transport                     0:04.000  │ Clips        │ Agent
Tracks         │ Dialogue   ▂▆▃▇▅▁▂▆▁▇▂▁▃▅             │ Mixer        │
Groups         │ Music      ▃▂▅▂▆▃▆▁▇▂▁▃▅▅             │              │

[Vector]     badge          Shapes • colour • publish                 Agent ▾
Tools          │ Artboard                                │ Properties   │ Agent
               │ Selected path and nodes                 │ Layers       │
               │ Zoom and selection                      │ Libraries    │

[Animation]  sting          Scene • keyframes • preview               Agent ▾
Tools          │ Stage                                   │ Properties   │ Agent
               │ Timeline / curves                        │ Library      │
               │ Frame  24  ◇───────────◇                │ History      │
```

### Agent panel with chat, module manager, settings and export dialog

```text
Agent      Activity | History          Editors    Agents    Updates
v2   00:04   Video                     Editor    Current   Latest   Size   Enabled
You   Swap the opening shot            Video     0.21.1    0.21.1   … MB   [on]
Read 12 clips                          Photo     —         0.24.6   … MB   Install
Trim opening by 0.4 s                  Motion    Downloading  ━━━━━━━───    Stop
Replace v2?  [Keep] [Approve]          Selected editor   Update   Roll back   Delete
[Ask about this cut…       Send]       Projects remain on disk.
[Pause]  [Stop]                         Missing editor    Install and open

Settings                               Export pack                   v2  00:27
Appearance  │ Dark   Light             ┌───── viewer ─────┐  16:9  9:16  1:1
Workspace   │ Accent   [Blue ▾]        │                  │  Audio  −14 LUFS
Speech      │ Motion   [Reduce]        │  Framing preview │  Captions  SRT / VTT
Agents      │ Dock     [Right ▾]       └──────────────────┘  Covers   3
Updates     │ [Reset layout]           Save to   [Choose folder]   Advanced
            │             [Done]                       [Cancel]   [Export pack]
```

## Screen migration checklist

The inventory covers the existing Studio steps, workspace modes, `app::Dialog` variants and `modules::Page` destinations. Preserve keyboard and accessibility behavior when replacing a control.

| Current surface | Change |
|---|---|
| Welcome, first run, save location, Projects and reopen | Put recents and project destination beside import. Let people start without an account. Summarize what stays local. |
| Simple / Pro, global bar and shortcuts | Stable switcher and document identity. Simple prioritizes guided steps. Pro exposes the editing controls. Group add and management with the switcher. |
| Drop, indexing, bins, transcript, missing shots, guidance | Compact pane with selectable rows, status and corrective actions. Keep import progress visible through navigation. |
| Brief, brand, styles, style library, templates, script, hooks and save template | Group related controls into compact inspector rows. Show selected style, strength, blend, brand and episode settings in place. |
| Versions, storyboard, cuts and approval | Rationale, time, frames and approval share a baseline. Keep rendering separate from approval. |
| Review, comments, mix and history | Synchronized viewers over one ruler, timed tasks and reversible changes. Open Video at the current time. |
| Export step, exports dialog and completed packs | Keep the picture next to delivery settings. Show formats, destination, progress, errors and an Open folder action. |
| Video, Motion, Photo, Sound, Vector and Animation | Render the running editor in the pane. Keep plan-level quick changes in context and preserve native inspector behavior. Remove floating placement controls. |
| Documents, change document, pending edits and cut selection | Persistent document strip, save state and explicit choice for unsaved edits when changing files. |
| Sound settings, narration and speech | Select inputs and languages with an inline readiness check. Keep recording consent explicit. |
| Full editor, Live, Sessions, leave / end editor, restart | Automatic background lifecycle, stable pane, recoverable document state and inline restart. Remove manual session housekeeping. Never lose work on close. |
| Agent picker, agent panel, task and permission dialogs | Prefer a detected agent. Separate setup from the named offline fallback. Stream real messages and tools. Keep a composer and Stop visible. |
| Store, editors, agent management, needs, update check and removal | One module manager with sizes, versions, toggles, progress, install, delete, update and rollback. Reuse the install control in missing-project prompts. |
| Appearance, settings, About | Neutral light and dark, separate accent, layout and motion. Keep app version, open-source credits and notices in About. |

## Review procedure

Use temporary profiles and synthetic projects. Check first use, every step, every persona, menus, settings, dialogs, loading, failure and recovery in both modes. Record native framebuffer captures. Review matching regions alongside the source crops, at normal scale and at a narrow width. Check focus by keyboard, long filenames, shortcuts while typing, two display scales, dock persistence, reduced motion, cancelled actions and whether a cold editor ever displaces a control. Record indexing frame samples separately from startup and GPU presentation. A screenshot alone cannot establish timing or window ownership.
