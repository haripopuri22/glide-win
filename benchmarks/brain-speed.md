# Speed: glide's brain against Freefall's

Freefall's own speed benchmark (`scripts/bench_speed.py` at the commit pinned
in Cargo.toml) run on one Windows PC, first on Freefall's brain as released,
then on the same brain with glide's patches (`packaging/brain-patches/`).
The benchmark plays recorded requests through the brain's real wire to a
simulated app, with a stand-in model of fixed, seeded latency (1.2 s to the
first token), so it measures the brain itself, not a model or glide's client.

Command, in a Freefall checkout with its dev dependencies:

    python scripts/bench_speed.py --runs 20 --endpoint release:0 --stt-ms 0 --seed 1

The settings of Freefall's published `benchmarks/speed-release-measured-model.json`.
Times in ms from the end of speech, p50 / p95. Machine: Intel64 Family 6
Model 142, Windows 11, Python 3.13.

## Freefall 0.3.0 (67d3757), as released

| scenario | endpoint | feedback | pointer | action | answer | done | planner calls | frames to model | success |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| search | -32 / -27 | -18 / 0 | 1214 / 1409 | 1242 / 1436 | - | 2277 / 2450 | 1.0 | 4.0 | 20/20 |
| answer | -31 / -26 | -14 / 0 | - | - | 1281 / 1393 | 1761 / 1892 | 1.0 | 2.0 | 20/20 |
| scroll | -8 / -2 | 40 / 52 | 40 / 52 | 72 / 82 | - | 256 / 284 | 0.0 | 0.0 | 20/20 |
| find | -13 / -4 | 6 / 25 | - | 1624 / 1840 | - | 3552 / 3765 | 1.0 | 4.0 | 20/20 |
| click | -11 / -6 | -2 / 10 | 1266 / 1402 | 1704 / 1842 | - | 2286 / 2431 | 1.0 | 4.0 | 20/20 |

## The same, with glide 1.0.2's four brain patches

| scenario | endpoint | feedback | pointer | action | answer | done | planner calls | frames to model | success |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| search | -32 / -26 | -19 / -9 | 1230 / 1388 | 1258 / 1414 | - | 2278 / 2337 | 1.0 | 4.0 | 20/20 |
| answer | -33 / -27 | -22 / -8 | - | - | 1273 / 1382 | 1754 / 1881 | 1.0 | 2.0 | 20/20 |
| scroll | -13 / -2 | 36 / 49 | 36 / 49 | 68 / 81 | - | 242 / 289 | 0.0 | 0.0 | 20/20 |
| find | -16 / -7 | -2 / 16 | - | 1622 / 1832 | - | 3548 / 3745 | 1.0 | 4.0 | 20/20 |
| click | -8 / -6 | 4 / 13 | 1264 / 1410 | 1702 / 1844 | - | 2293 / 2454 | 1.0 | 4.0 | 20/20 |

Every median is within 16 ms of upstream's, inside run-to-run noise: glide's
patches cost no speed. For reference, Freefall's published run on an Apple
M1 Pro: done p50 search 2178, answer 1668, find 3073, click 2221 ms.

Not measured here: glide's Windows client (screen capture, the accessibility
table, input). That needs the same stand-in model driving glide against
`examples/glide_fixture.rs`.
