# Risks and decisions already made

| Risk | Decision or mitigation |
|---|---|
| Upstream editors are still evolving | Pin every release and test the public interfaces through the adapter. Report issues upstream and keep embedding changes isolated. |
| Upstream renames commands weekly | All calls go through `craft-adapter` intents. The update bot only ships pins that pass the contract tests |
| Different egui versions per app | Separate processes (never link them together) |
| A driver may lack compatible GPU sharing | The [windowless backends](EMBEDDING.md) check each shared surface and fail inside the pane. Keep quick tools available. Require a native single-window audit on each target before publishing. See [platform evidence](../PROGRESS.md#final-status). |
| Closing a hidden session can discard unsaved work | Check every available document flag before idle shutdown. Keep sessions with unknown state open. Respect the editor's Save, Discard or Cancel decision when changing projects or quitting. |
| A published archive could be stale, corrupt or built for another platform | Verify the trusted signature, catalog revision, API, target, size and digest. Health-check editors and preserve the previous activation |
| An app upgrade could interrupt work or leave an unusable installation | Stage the signed offer separately, wait for a committed clean exit, then probe the replacement and restore the previous copy on failure. Rehearse the [native updater](MODULES.md) on each target. |
| FilmCraft slow on big footage, limited delivery codecs | Proxies. Export H.264/ProRes only at first |
| No project interchange between FilmCraft and EffectCraft | Render motion graphics to files and import them into FilmCraft. Keep the `.ecproj` for re-editing |
| Trademarks | Never use the ArtCraft name or marks. Credit the open-source apps in About |
| Platform terms (YouTube) | No downloading. Users drop in files |
| Using personal ChatGPT/Claude subscriptions through ACP in a distributed product | Auth stays in the user's own agent CLI. Review each provider's terms before a commercial launch |
| An external agent could receive private project information | Require a local provider choice. Expose scoped project data, transcripts and keyframe metadata. Keep source footage and style references local. Review the [limits of agent access](AGENTS_ACP.md#scope-and-protocol). |
| Same-looking AI edits | Style Library, structurally different variant strategies, taste profile |
