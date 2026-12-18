# glide-win's changes to Freefall's brain

The bundle installs Freefall's brain (MIT, Copyright (c) 2026 Freefall
contributors) from https://github.com/walidboulanouar/freefall at the
commit pinned in Cargo.toml, with these patches applied in name order by
`packaging/bundle-brain.ps1`:

- `empty-reply-retry.patch`: an empty planner reply ends the task only
  when it is the third in a row; before that the brain plans again. Freefall
  0.3.0 stops a task on the first empty reply; gpt-6-luna sends one about
  one turn in nine in glide's suite (14 of 131 turns) and plans fine on the
  next, as 0.2.0 let it.
- `focus-report-wait.patch`: a keyboard line (typed text with a space,
  Return) that would ask only because nothing names the focused element
  waits up to 2.5 s for the client's focus report and is judged again with
  it. The brain judges a line when it plans it, usually right after the
  `open` or click that moved focus, before a report of the new focus can
  count; glide's client reports focus with each frame. A focused element
  with a risky name (Send, Delete) still asks.
- `open-on-windows.patch`: the planner prompt offers `open "Name"` on
  Windows, as upstream does on macOS, and says to use it rather than Start,
  Run or alt+tab; the Background refusal points to it too. Upstream's
  Windows client cannot open apps, so upstream offers it on macOS only;
  glide's client opens apps by name (`src/session/open_app.rs`). Without
  it the model opened apps through Win+R and Start search, which ask for
  a confirmation and type into Windows' own search.
- `unseen-results.patch`: a task whose result does not show on screen is
  not finished early, before the planner's next turn. A question ("tell me
  this PC's name") waits until a `say` line ran; a copy ("copy the Omega
  sign") waits for the planner's own `done`. Upstream ends a task as soon
  as its step_done check sees the goal on screen: for a question the answer
  is showing but was never said, and a copy cannot be seen at all.

Everything else is upstream's code as it was.
