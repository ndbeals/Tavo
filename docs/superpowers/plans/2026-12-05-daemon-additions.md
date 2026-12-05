# Daemon additions

Notes per D item of the "Daemon additions" outlines in `2026-12-04-gui-build.md`.

## D1: Config edits and change events

Built:
- `Edit` has every former `Change` but `SetSettings`; `MouseSetting`, `NewProfile`, `LinkWhen`, `ZoneLighting` and `Effect` moved to `tavo-core`.
- `running_apps` on `Profile` and `ProfileSummary` (file key `running_apps`, written only when not empty); `tavo profile link --running`; `profile list` marks those links.
- `Event::ConfigChanged` and `Event::History` on `Topic::Profiles`, both in the snapshot. Protocol 0.3.0.
- The window's connector sends every `Edit`, refetches on `ConfigChanged` and follows `History`.

Decisions:
- `ProfilesReply` also carries `history`, so the window has it before a request is answered.
- `config.edit`, `config.undo` and `config.redo` answer only once the change is published.
- Macro names are no longer ids: any 1 to 64 characters on one line, not all spaces. The window names new macros "New macro" and lets them be renamed freely, which the old rule refused. An older daemon rejects a file with such a name.
- Cycle and breathing lighting, and disabling a profile's lighting, are refused (the whole batch) until D5. D5 has to fold `ZoneLighting` into `Lighting`, or keep it as the edit's form.
- `SetOnboardSlot` allows a slot another profile holds, as a hand edit does; it shows as the `DuplicateSlot` problem, and the window's dialog doesn't offer such a slot.
- `SetSettings` stays in the window's `Change` until D2.

Unverified:
- No daemon, CLI or window was run by hand: all of it is tested in-process, on temp folders.
- A macro with no steps and a `Text("")` step are accepted and saved. What the mouse does with an empty repeating macro saved to an on-board slot is untried (no flash was written).
- Running links are stored and shown but switch nothing until D11.
