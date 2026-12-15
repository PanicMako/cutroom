# Risks and decisions already made

| Risk | Decision or mitigation |
|---|---|
| Craft apps are alpha (FilmCraft rated itself ~56% production-ready, EffectCraft ~45%, Oct–Nov 2026) | The adapter layer, contract tests and pinned versions. Report upstream bugs; don't fork |
| Upstream renames commands weekly | All calls go through `craft-adapter` intents. The update bot only ships pins that pass the contract tests |
| Different egui versions per app | Separate processes (never link them together) |
| Embedding is hard on macOS and Wayland | Tiered approach, tier 1 always works, tier 3 patch proposed upstream |
| FilmCraft slow on big footage, limited delivery codecs | Proxies. Export H.264/ProRes only at first |
| No project interchange between FilmCraft and EffectCraft | Render motion graphics to files and import them into FilmCraft. Keep the `.ecproj` for re-editing |
| Trademarks | Never use the ArtCraft name or marks. Credit the open-source apps in About |
| Platform terms (YouTube) | No downloading. Users drop in files |
| Using personal ChatGPT/Claude subscriptions through ACP in a distributed product | Auth stays in the user's own agent CLI. Review each provider's terms before a commercial launch |
| Agents can't see video | The media brain index plus keyframes for vision-capable agents |
| Same-looking AI edits | Style Library, structurally different variant strategies, taste profile |
