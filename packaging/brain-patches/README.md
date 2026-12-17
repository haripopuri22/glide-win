# glide-win's changes to Freefall's brain

The bundle installs Freefall's brain (MIT, Copyright (c) 2026 Freefall
contributors) from https://github.com/walidboulanouar/freefall at the
commit pinned in Cargo.toml, with these patches applied in name order by
`packaging/bundle-brain.ps1`:

- `open-on-windows.patch`: the planner prompt offers `open "Name"` on
  Windows, as upstream does on macOS, and says to use it rather than Start,
  Run or alt+tab; the Background refusal points to it too. Upstream's
  Windows client cannot open apps, so upstream offers it on macOS only;
  glide's client opens apps by name (`src/session/open_app.rs`). Without
  it the model opened apps through Win+R and Start search, which ask for
  a confirmation and type into Windows' own search.
- `answer-before-done.patch`: a task that asks to be told something
  ("tell me this PC's name", "what's the temperature") is not finished
  early, before the planner's next turn, until a `say` line ran. Upstream
  ends a task as soon as its step_done check sees the goal on screen, which
  for a question means the answer is showing but was never said.

Everything else is upstream's code as it was.
