# Long tasks: how far one request goes

`tests/desktop/run.ps1 -Tier long` runs requests of many steps on glide's
fixture app (`examples/glide_fixture.rs`), in Drive, each with the 5 minutes
the tray gives a task, and reports how far it got from the fixture's own
record, its steps, and where the time went: waiting for the brain (the
model, the safety check, a fresh look at the screen) or running on this PC.
Typed requests (the speech tier tests hearing), `openai:gpt-6-luna`, one
Windows PC, 2026-12-20.

    cargo build --release --examples
    powershell -NoProfile -File tests\desktop\run.ps1 -Tier long,live

| Request | glide 1.0.9 | with #69 and #71 |
|---|---|---|
| Search for Jev and open the second result; then search for Kale and open the third; then open the find bar | 1 of 5 milestones; 30 steps, 32 s; stopped after 10 turns | **5 of 5**; 16 steps, 14 s (brain 7.4 s, here 5.4 s) |
| Scroll the list all the way to the bottom, then say what its last row says | passed; 3 steps, 6 s | passed; 2 steps, 4 s |
| One at a time, search for each of eight words | 1 of 8; 41 steps, 42 s; stopped after 10 turns | 7 of 8; 20 steps, 19 s |
| Live (Guide, spoken): "What does the label just under the search field say?" | passed; answered 13.5 s after `glide live` started | passed; 10.4 s |

What limits a long request:

- **Ten model turns in Drive** (six in the other modes): Freefall's
  `DRIVE_MAX_TURNS`. A turn can send several commands, so the chained
  request fit easily.
- **The model's place in a list.** Each turn sees the newest screenshot,
  the request and its own notes, not a record of what it already did. With
  eight words it searched "apple" three times, never sent "bread", and then
  said all eight were done; an earlier run repeated three words and ran out
  of turns. Split such a request ("search for apple, bread and coffee",
  then "now dates, eggs and figs"): the tray hands the brain the last six
  tasks, so a follow-up knows what came before.
- **Time** was never the limit: the longest run took 43 s of the 300.

What the tier found in glide itself, both fixed:

- #69: typing into a one-line box that already held text added to it
  ("jevjev", "applebread"), as Freefall's Windows client does; on the Mac
  it replaces. The model saw the wrong search and retried until its turns
  ran out.
- #71: focusing such a box left the caret at the start, and a plain Win32
  box may ignore Ctrl+A, so "focus, Ctrl+A, type" gave "breadapple". On the
  Mac, focusing a one-line box selects what it holds; now it does here.

## Live, hands-free, in Drive

`-Tier live` also says "Search for apple. Then search for bread. Then open
the find bar." to `glide live --mode drive` (Gemini Live), with no hotkey.

| | Result |
|---|---|
| Freefall's Live prompt (2026-12-22) | 0 of 3, four runs: Live did the steps itself, by screen position and keys; it clicked off the box, skipped a search, or typed onto what the box held ("appleapplebreadapplebread") |
| With `live-fill-replaces.patch` | **all 3 steps in 4 of 6 runs** (12 to 17 s): Live hands the request to the planner, which uses element commands. One run handed over after the first two sentences and did those two; one said it would and called no tool |

The patch has Live delegate any request of more than one step and fill a
field with click, Ctrl+A, then type; glide makes Ctrl+A select all even in
a plain Win32 box that ignores it (`src/session/select_all_key.rs`). Live
is a preview: for a long task, "Hey glide" (the planner alone) is the
sure way.
