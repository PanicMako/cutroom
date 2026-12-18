# Upstream snapshot · 2026-12-15

Checked the latest stable GitHub releases, resolved their tags, verified each checkout
against [the lockfile](../modules/index.toml), and verified the universal macOS CLI archives
against the SHA-256 digests on the releases. All six Cargo.lock files resolve egui and eframe
0.37.0 and wgpu 30.0.1. The apps still use different egui patches and stay in separate processes.

Run `CUTROOM_PYTHON=python3.13 just sources cli-tools` on macOS with Python 3.11+.
`cargo run -p craft-adapter --example inventory` captures the actual CLI help and MCP schemas
under `out/inventory/`. The lists below come from headless `tools/list`. Advertised UI tools
can still require a window. All desktop transports use loopback, one JSON object per line.
The method lists cover the transport. Subcommands of `engine.execute` are a separate,
dynamic catalog. Choose free ports per launch. Use absolute paths inside a project.
Read each pinned `docs/control-protocol.md` and both available `docs/agents.md` files
(Video and Motion). The other four tags provide `docs/mcp.md` instead.

## Launcher version file

All six pinned desktop releases honor the [shared launcher configuration](https://github.com/storytold/craft-libs/blob/22334cf00f062aa4a34d8a4a26257e4397f46cb7/crates/update/src/pins.rs). For a Cutroom-managed launch, set `CRAFT_VERSIONS_FILE` in the child environment to an absolute path in its private profile. The file contains one entry keyed by the upstream application ID. For example, Vector at the current pin reads `{"apps":{"vectorcraft":{"Pinned":"v0.25.3"}}}`. A bundled executable uses the source lock. A managed executable uses its installed version without the package build metadata.

This setting leaves version selection with the launcher during startup and manual update checks. A missing file defaults to standalone updates. On a pin bump, check the application ID, the environment variable and the pinned-track behavior in the selected update dependency. The adapter does not edit the user's shared launcher file or change upstream UI code.

## FilmCraft · Video · v0.21.1

- CLI — exec, run, commands, describe, inspect, import, export, render, probe, bench-decode, mcp, help.
- MCP — command_batch, command_list, command_run, doc_inspect, media_import, project_inspect, render_frame, render_preview, sequence_inspect, ui_click, ui_control, ui_drag, ui_elements, ui_inspect, ui_key, ui_screenshot, ui_type.
- Control — engine.execute, engine.commands, ui.menu.invoke, ui.menu.list, ui.inspect, ui.docking, ui.elements, ui.set, ui.panel.show, ui.panel.close, ui.click, ui.move, ui.drag, ui.scroll, ui.key, ui.type, ui.timeline.hit, ui.timeline.locate, ui.playback, ui.screenshot, ui.resize, ui.focus, perf.stats, app.quit.
- Versioned UTF-8 JSON `.fcproj`. Use `filmcraft-cli --project p.fcproj export movie.mp4 --range entire` or `file.exportMedia` with wait. Fail on offlineMedia even when the job reports success. Time uses 254016000000 ticks per second. Prefer seconds or frame objects.
- The current convention is port 9886. Generate a fresh 32-byte random hex credential in the launch environment for FILMCRAFT_CONTROL_TOKEN and pass it on every control request. The bridge takes `--bridge 127.0.0.1:PORT`. Headless MCP accepts `--project` and has no root confinement flags. Keep agent access behind the adapter. UI tools require bridge mode.

## EffectCraft · Motion · v0.26.0

- CLI — info, commands, exec, run, props, get, set, render-frame, render, bench, script, replay, mcp.
- MCP — list_commands, describe_command, execute_command, run_script, get_project, get_comp, get_layer, get_property, set_property, add_keyframe, add_effect, list_effects, list_fonts, get_state, render_frame, open_project, save_project, undo, redo, history, script_ui, batch, command_list, command_run, render_preview, command_batch, doc_inspect.
- Bridge adds screenshot, ui_inspect, ui_elements, ui_click, ui_drag, ui_key, ui_type, ui_set, control.
- Control — engine.execute, engine.commands, ui.menu.invoke, ui.menu.list, render.frame, ui.inspect, ui.elements, ui.set, ui.panel.show, ui.panel.close, ui.playback, ui.resize, ui.focus, app.quit, ui.click, ui.move, ui.drag, ui.scroll, ui.key, ui.type, ui.viewer.locate, ui.viewer.hit, ui.timeline.locate, ui.screenshot, ui.dock.
- Versioned JSON `.ecproj`. `effectcraft-cli render p.ecproj --comp Main --out main.mov --format prores`. Start CLI edits with `--empty` to avoid the demo. MCP can open_project and save_project explicitly. Use comp.new, layer.newText and keyed properties for editable titles. Key times default to layer time. Bridge uses `--bridge PORT`, conventionally 9877, with an unauthenticated control port.

## PhotoCraft · Photo · v0.24.6

- CLI — convert, info, run, batch, droplet, commands, mcp, serve, help.
- MCP — agent_folders, command_batch, command_list, command_run, doc_close, doc_export, doc_export_data_sets, doc_export_layers, doc_import_data_sets, doc_inspect, doc_new, doc_open, doc_place, doc_replace_smart_object, doc_save, doc_select, jobs_cancel, jobs_list, render_preview, session_list.
- Bridge adds ui_inspect, ui_screenshot, ui_pointer, ui_menu_invoke, ui_set, control_call. doc_select and doc_close need headless mode.
- Control — auth.challenge, auth, engine.execute, engine.commands, jobs.list, jobs.cancel, ui.inspect, ui.set, ui.menu.invoke, ui.menu.list, ui.dialog.open, ui.dialog.set, ui.dialog.confirm, ui.dialog.cancel, ui.dialog.apply, ui.window.open, ui.window.close, ui.pointer, ui.click, ui.move, ui.key, ui.type, ui.resize, ui.gpu.simulateLoss, ui.notice.post, ui.screenshot, ui.focus, app.open, app.save, app.quit.
- Native `.pcraft` bundle or layered PSD/PSB interchange. `photocraft-cli convert cover.psd cover.png`, or use doc_open, command_run, doc_save and doc_export. Force `mcp --headless` with automation roots to avoid connecting to a personal session. For a live bridge use `--bridge 127.0.0.1:PORT` and a private control token file in app data. The bridge handles mutual challenge authentication. Grant roots on the desktop side.

## SoundCraft · Sound · v0.21.0

- CLI — info, convert, run, script, commands, describe, app, mcp, parity, plugins, help.
- MCP — list_commands, execute, batch, inspect_session, new_session, open_session, save_session, import_audio, bounce_mix, parity, screenshot, ui_inspect, ui_set, menu_invoke, click, drag, key.
- Control — engine.execute (command), engine.commands, engine.parity, session.inspect, audio.health, ui.inspect, ui.set, ui.menu.list, ui.menu.invoke, ui.click, ui.drag, ui.scroll, ui.zoom, ui.move, ui.key, ui.text, ui.screenshot, app.quit.
- JSON `.scraft` session with Audio Files directory. `soundcraft-cli run --demo --bounce mix.wav` or import_audio, execute and bounce_mix. Bridge uses `mcp --connect PORT`. UI commands require a live session. Use an isolated SOUNDCRAFT_CONFIG_DIR and --no-audio for desktop validation.

## VectorCraft · Vector · v0.25.3

- CLI — mcp, run, commands, convert, info, thumbnail, bench, perf.
- MCP — command_list, command_run, command_batch, doc_inspect, render_preview, ui_inspect, ui_screenshot, list_commands, run_command, inspect_document, inspect_ui, select_tool, pointer_gesture, draw_path, draw_shape, set_paint, press_key, type_text, answer_dialog, invoke_menu, open_panel, screenshot, open_file, save_file, export, add_text, apply_effect, pathfinder, transform, create_graph, text_wrap, undo, redo, agent_folders.
- Control — engine.execute, engine.commands, document.inspect, ui.inspect, ui.menu.list, ui.menu.invoke, ui.contextMenu.list, ui.tool.select, ui.tool.list, ui.pointer, ui.key, ui.text, ui.move, ui.click, ui.drag, ui.wheel, ui.set, ui.docking, ui.dialog.set, ui.dialog.confirm, ui.dialog.cancel, ui.screenshot, ui.render, ui.resize, ui.focus, app.open, app.save, app.export, app.quit.
- Native `.vectorcraft` JSON. `vectorcraft-cli convert art.vectorcraft art.png --width 1280`. Force `mcp --headless` with roots. Explicit `--connect 127.0.0.1:PORT` is deprecated. Auto-discovered windows use authentication and their own folder grants.

## AniCraft · Animation · v0.3.0

- CLI — info, fla-dump, render, render-seq, gif, apng, webp, export, formats, commands, run, exec, new, guide, bench, serve, mcp, help.
- MCP — anicraft_commands, anicraft_run, anicraft_run_script, anicraft_document, anicraft_render.
- Control — hello, tools.list, tools.call. Protocol 2 requires a token on each request and roots on file calls. Use the session environment ANICRAFT_CONTROL_TOKEN. No ui.inspect or ui.screenshot.
- Native `.anicraft` JSON. `anicraft-cli render shot.anicraft --frame 24 --out shot.png`. CLI frames are one-based, script frames zero-based. MCP opens a positional document or `--bridge PORT`. Both automation root flags are mandatory.
