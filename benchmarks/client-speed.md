# Speed: glide's Windows client, on Freefall's benchmark

`tests/desktop/bench.ps1` runs Freefall's speed benchmark with glide in the
loop: the brain glide ships, the same stand-in model and decider as
Freefall's `scripts/bench_speed.py` (1.2 s to the first token, 0.4 s a
decision), the same five requests, but glide captures the real screen, reads
the accessibility table and acts on its fixture app
(`examples/glide_fixture.rs`), which logs when each action lands. Typed
requests (no speech-to-text), Background mode, 20 runs a request, one
Windows PC. Times in ms from glide's start, p50 / p95.

    cargo build --release --examples
    powershell -NoProfile -File tests\desktop\bench.ps1 -Glide <folder with glide.exe> -Runs 20

## glide 1.0.2

| request | session | action | landed | answer | done | success |
|---|---:|---:|---:|---:|---:|---:|
| search | 123 / 177 | 2128 / 2191 | 2224 / 2273 | - / - | 3223 / 3363 | 20/20 |
| answer | 131 / 179 | 1698 / 1762 | - / - | 1698 / 1762 | 2200 / 2247 | 20/20 |
| scroll | 132 / 238 | 417 / 724 | 748 / 1036 | - / - | 1621 / 2029 | 20/20 |
| find | 120 / 181 | 2133 / 2226 | 2136 / 2230 | - / - | 3227 / 3351 | 20/20 |
| click | 104 / 152 | 2052 / 2106 | 2057 / 2111 | - / - | 3253 / 3314 | 20/20 |

`session`: glide connected; `action`: glide acknowledged the first acting
command; `landed`: the fixture saw it; `done`: glide exited at the task's end.

## Where the time goes

The brain's own clocks for each run's first command (medians, ms), against
Freefall's brain-only run ([brain-speed.md](brain-speed.md)) on its
simulated app:

| first command | stage | Freefall, simulated app | glide 1.0.2 |
|---|---|---:|---:|
| `type #N` | model's first token | 1198 | 1214 |
| `type #N` | safety check before sending | 34 (fast path) | 499 |
| `type #N` | sent until a frame shows the change | 178 | 644 |
| `click X Y` | safety check before sending | 439 | 435 |
| `click X Y` | sent until a frame shows the change | 168 | 748 |
| `press #N` (button) | sent until a frame shows the change | - | 645 |

Two gaps, both glide's to close:

1. The gate's fast path skips the decider for `type #N` into, and `press #N`
   on, an ordinary named text field, but knows only the Mac's roles
   (`AXTextField`, `AXSearchField`). Windows names a text box `field`, so
   on Windows every such line waits for a decision.
2. glide sends a frame once a second while a task runs, so the brain waits
   about half a second, on average, to see what an action did. The Mac
   client sends frames as the screen changes.

## Changes since

- Frames soon after glide acts (#39): median task time search 3222 ->
  2948 ms, scroll 1619 -> 866, find 3219 -> 2896, click 3263 -> 2828;
  answer, with no action, unchanged.
- The gate's fast path on Windows (`windows-fast-path.patch`, with glide
  listing a native one-line Edit as `textfield`): `type #N` into a named
  one-line field no longer waits for a decision; first action of the
  search request 2135 -> about 1700 ms (median dispatch 501 -> 96 ms).
