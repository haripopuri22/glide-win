# glide-win's change to Freefall's client core

Freefall's `freefall-client-core` (MIT, Copyright (c) 2026 Freefall
contributors), from https://github.com/walidboulanouar/freefall at rev
67d375713405aab12cea4bc5eadab121d822af71, `clients/core`, with five changes:

- `src/session.rs`: `Opener` and `Client::set_opener`. Upstream answers
  `open "Name"` with "this client cannot open apps or folders yet" in every
  mode that acts. With an opener set, the session calls it instead. The
  Private-mode check before it (only the target app may be opened) and the
  dry-run plan are unchanged.
- `src/session.rs`: `Client::received`, every command line the brain sent
  and when it arrived, so glide can show what it was asked to do
  (`GLIDE_TRACE=1`) and how long each step waited on the brain.
- `src/change.rs` and `capture_once`: each frame's `changed_rect`, the
  largest patch that changed since the last frame (decoded at an eighth of
  its size; adds the `jpeg-decoder` crate). Upstream sends none, so the brain takes every
  change for a large one and asks its model whether the plan went stale:
  on a screen with a ticking clock or a busy terminal, every plan stopped.
- `Focus`, `FocusReader` and `set_focus_reader`: with each frame,
  `client.state` reports the element with keyboard focus (`ax_focus`, with
  `after_cmd`), read by the app. Upstream's Windows client reports none,
  so with the full screen shared the brain asked before every typed space.

- The role `textfield` (`src/privacy.rs` CONTROLS, and the Background
  refusal to press a text box in `src/session.rs`): glide lists a native
  single-line Win32 Edit as `textfield`, as the Mac lists AXTextField
  apart from AXTextArea (`src/session/single_line_fields.rs`).

Everything else is upstream's code as it was. `Cargo.toml` spells out the
workspace values it inherited. glide-win builds against this copy through
`[patch]` in its own Cargo.toml; drop it once upstream has a launcher.

## Live mode (glide-win)

`session.rs`: `Client::live_start(provider, speak)` and `live_stop()` send
`live.start` / `live.stop`; `send_audio(pcm)` sends microphone audio as media
kind 2; `set_voice_sink` receives the agent's voice (media kind 3, which the
skeleton dropped) and `set_live_sink` each `live.*` event with its data
(`BrainEvent::Other` keeps only the type). `VoiceSink` and `LiveSink` are
exported from `lib.rs`.

## Live lookups on the full screen (glide-win)

`Session::set_lookup_target`: with the whole screen shared, `ax.query` (a
Live lookup of "the search field") is answered with the elements of the app
in front, which glide names (not glide's own windows). Upstream answers it
with nothing, so every Live click on the full screen was a grounding
model's guess on a downscaled frame. Password fields stay out, as in every
element table.

## Keys after the window changed (glide-win)

`Session::mapping_for`: a key or text line (`press ctrl+l`, `type "…"`)
whose frame is no longer kept runs with the newest frame. Upstream refused
it with `no_frame_mapping`, so when a new window replaced the one a step
was planned on (Chrome's profile picker giving way to the browser), the
key failed and the brain stopped the task. Pointer lines still need their
own frame: a click planned on a window that is gone could land anywhere.

