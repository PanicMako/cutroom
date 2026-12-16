# Risks and decisions already made

| Risk | Decision or mitigation |
|---|---|
| Craft apps are alpha (FilmCraft rated itself ~56% production-ready, EffectCraft ~45%, Oct–Nov 2026) | The adapter layer, contract tests and pinned versions. Report upstream bugs; don't fork |
| Upstream renames commands weekly | All calls go through `craft-adapter` intents. The update bot only ships pins that pass the contract tests |
| Different egui versions per app | Separate processes (never link them together) |
| Cross-process windows can be obscured by the window manager | Native quick tools by default. Tier 1 for full editors with a recovery button. Linux docking requires X11 or XWayland. See [platform evidence](../PROGRESS.md) |
| Closing a hidden session can discard unsaved work | Check all available document flags before idle shutdown. Keep sessions with unknown state open. Ask before quitting or switching projects |
| A published archive could be stale, corrupt or built for another platform | Verify the trusted signature, catalog revision, API, target, size and digest. Health-check editors and preserve the previous activation |
| FilmCraft slow on big footage, limited delivery codecs | Proxies. Export H.264/ProRes only at first |
| No project interchange between FilmCraft and EffectCraft | Render motion graphics to files and import them into FilmCraft. Keep the `.ecproj` for re-editing |
| Trademarks | Never use the ArtCraft name or marks. Credit the open-source apps in About |
| Platform terms (YouTube) | No downloading. Users drop in files |
| Using personal ChatGPT/Claude subscriptions through ACP in a distributed product | Auth stays in the user's own agent CLI. Review each provider's terms before a commercial launch |
| Agents can't see video | The media brain index plus keyframes for vision-capable agents |
| Same-looking AI edits | Style Library, structurally different variant strategies, taste profile |
