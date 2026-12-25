# glide-win's changes to Freefall's brain

The bundle installs Freefall's brain (MIT, Copyright (c) 2026 Freefall
contributors) from https://github.com/walidboulanouar/freefall at the
commit pinned in Cargo.toml, with these patches applied in name order by
`packaging/bundle-brain.ps1`:

- `confirm-five-minutes.patch`: the user has five minutes to answer a
  confirmation, not one; no answer still means no. glide's box counts the
  time down in its title (`src/session/confirm.rs`).
- `empty-reply-retry.patch`: an empty planner reply (nothing of the turn
  ran) goes on to the next turn, as 0.2.0 did, with the feedback and
  pictures the empty call took and a note that the reply was empty; the
  third empty reply in a row stops the task, as upstream does at the first.
  gpt-6-luna sends one about one turn in nine in glide's suite and plans
  fine on the next turn; asked the very same request again, it came back
  empty three times in a row. Upstream's
  `test_empty_plan_stops_without_sending_the_screen_again` fails on purpose
  (3 requests, not 1).
- `focus-report-wait.patch`: a keyboard line (typed text with a space,
  Return) that would ask only because nothing names the focused element
  waits up to 2.5 s for the client's focus report and is judged again with
  it. The brain judges a line when it plans it, usually right after the
  `open` or click that moved focus, before a report of the new focus can
  count; glide's client reports focus with each frame. A focused element
  with a risky name (Send, Delete) still asks.
- `live-fill-replaces.patch`: Live's prompt hands a request of more than
  one step to the planner, whole and in the user's words, and acts itself
  only for one quick step; to fill a field it says click, select all, then
  type. Upstream's Live prompt delegates only "long or multi-app jobs" and
  fills a field with click then type. Gemini Live did a three-step request
  itself, by screen position and keys: it clicked off the box, skipped a
  search, and typed onto what the box held ("appleapplebread"), 0 of 3 in
  glide's suite, four runs. With the patch, six runs: four did all 3 steps
  (12 to 17 s, the planner using element commands); one delegated after
  the first two sentences and did those two; one said it would and called
  no tool. Asking Live to wait for the whole request did worse (1 of 3).
- `live-windows-roles.patch`: Live's target lookup (`live/resolve.py`)
  knows the Windows client's roles (`field`, `textfield`, `button`,
  `link`, `tab`, `menuitem`, ...) beside the Mac's (`AXTextField`, ...).
  Upstream knows only the Mac's, so on Windows "the search field" scored
  below its bar and every spoken target went to a model pick or a vision
  guess on a downscaled frame: before, none of "search field", "Search
  button", "find button" matched a fixture-like table; after, all did.
- `open-on-windows.patch`: the planner prompt offers `open "Name"` on
  Windows, as upstream does on macOS, and says to use it rather than Start,
  Run or alt+tab; the Background refusal points to it too. Upstream's
  Windows client cannot open apps, so upstream offers it on macOS only;
  glide's client opens apps by name (`src/session/open_app.rs`). Without
  it the model opened apps through Win+R and Start search, which ask for
  a confirmation and type into Windows' own search.
- `return-asks-setting.patch`: with `GLIDE_RETURN_ASKS=off`, which glide
  sets unless the user ticks **Ask before Enter in text boxes** (off by
  default since 1.0.14), a plain
  Return (Shift at most) into a text box the client named no longer asks
  because Return there may send. Unknown focus still asks (it may be a
  Delete button); `focus-report-wait.patch` then waits for glide's focus
  report and judges again. The rules (Ctrl+Return and other send
  shortcuts, typed line breaks), the name floor (Send, Delete, Pay) and a
  risk score at the threshold still ask.
- `unseen-results.patch`: a task whose result does not show on screen is
  not finished early, before the planner's next turn. A question ("tell me
  this PC's name") waits until a `say` line ran; a copy ("copy the Omega
  sign") waits for the planner's own `done`. Upstream ends a task as soon
  as its step_done check sees the goal on screen: for a question the answer
  is showing but was never said, and a copy cannot be seen at all.
- `windows-fast-path.patch`: the safety gate's fast path, which allows
  `type #N` into or `press #N` on an ordinary named one-line text field
  without asking the decider, covers glide's `textfield`: a native
  single-line Win32 Edit (`src/session/single_line_fields.rs`), as the Mac
  lists AXTextField apart from AXTextArea. Any other Windows text box (a
  multi-line Edit, a document, a web page's input) stays `field` and still
  asks. `textfield` joins `field` in the brain's text-input and
  single-line role sets. Its element lines act through UI Automation only
  (SetValue, Focus), never a click at the centre, which `ax_only` asks of
  the Mac client, and a password box never reaches the table. A
  textfield's automation id that is only a number (its control number,
  which glide checked) is not a name for the digit rule; its title and
  label still are. `tests/test_glide_windows_fast_path.py` covers it. On
  the client benchmark a `type #N` reached the app ~420 ms sooner (median
  dispatch 501 -> 96 ms, `tests/desktop/bench.ps1`).

Everything else is upstream's code as it was.
