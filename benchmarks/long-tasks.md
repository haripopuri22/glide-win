# Long tasks: how far one request goes

`tests/desktop/run.ps1 -Tier long` runs requests of many steps on glide's
fixture app (`examples/glide_fixture.rs`), in Drive, each with the 5 minutes
the tray gives a task, and reports how far it got from the fixture's own
record, its steps, and where the time went: waiting for the brain (the
model, the safety check, a fresh look at the screen) or running on this PC.
Spoken requests, `openai:gpt-6-luna`, one Windows PC, 2026-12-20.

    cargo build --release --examples
    powershell -NoProfile -File tests\desktop\run.ps1 -Tier long,live

| Request | glide 1.0.9 | with #69 (typing replaces a one-line field) |
|---|---|---|
| Search for Jev and open the second result; then search for Kale and open the third; then open the find bar | 1 of 5 milestones; 30 steps, 32 s; stopped after 10 turns | **5 of 5**; 7 steps, 14 s (brain 12.0 s, here 1.1 s) |
| Scroll the list to the bottom and say what its last row says | passed; 3 steps, 6 s | passed; 6 steps, 13 s |
| One at a time, search for each of eight words | 1 of 8; 41 steps, 42 s; stopped after 10 turns | 7 of 8; 38 steps, 16 s; stopped after 10 turns |
| Live (Guide): "What does the label just under the search field say?" | passed; answered 13.5 s after `glide live` started | - |

What limits a long request:

- **Ten model turns in Drive** (six in the other modes): Freefall's
  `DRIVE_MAX_TURNS`. A turn can send several commands, so ten turns did
  seven steps of the chained request with turns to spare.
- **The model's place in a list.** Each turn sees the newest screenshot,
  the request and its own notes, not a record of what it already did. With
  eight words to search, it searched three of them three times over and ran
  out of turns before the last. Split such a request ("search for apple,
  bread and coffee", then "now dates, eggs and figs"): the tray hands the
  brain the last six tasks, so a follow-up knows what came before.
- **Time** was never the limit here: the longest run took 42 s of the 300.

Before #69, typing into a field that already held text added to it
("jevjev", "applebread"), as Freefall's Windows client does; the model saw
the wrong search and retried until its turns ran out.
