# Benchmarks

The goal is a faster path from the end of speech to the first action than
any other voice agent, and to show it with numbers anyone can rerun. The
benchmarks run offline: no microphone, model or network.

The method and recordings are Freefall's (its `BENCHMARKS.md`, at commit
`2c67a77`), so our numbers compare with theirs line by line. Each change that
claims to be faster adds a section here with its table.

## End of speech: when the request is over

```powershell
cargo run --release --bin glide-bench          # 30 runs per audio, seed 1
```

Each recording gets seeded room noise (about -60 dBFS) and a 3 s tail, and is
fed in 40 ms chunks. Times are ms from the end of the last 20 ms frame of the
speech louder than -40 dBFS. A cut-off ended the request before the speech
did, which loses the rest of what was said.

- `pause` and `trailing` have a pause inside the request: an endpoint that
  ends too soon cuts them off.
- `scroll+cough` is "Scroll down", 300 ms of quiet, then a cough.
- `scroll+fan` is "Scroll down" followed by a fan close to the mic.

### Baseline: energy endpoint

`EndpointSettings::baseline`, the same rules and settings as Freefall's
energy endpoint: 500 ms of quiet ends the request, steady noise for 750 ms
ends it too. 2026-12-16, Windows 11, release build.

| audio | endpoint p50 / p95 | cut off early | no end within 3 s |
|---|---:|---:|---:|
| answer | 520 / 520 | 0/30 | 0/30 |
| click | 540 / 540 | 0/30 | 0/30 |
| find | 540 / 540 | 0/30 | 0/30 |
| pause | 520 / 520 | 0/30 | 0/30 |
| scroll | 540 / 540 | 0/30 | 0/30 |
| search | 520 / 520 | 0/30 | 0/30 |
| trailing | 540 / 540 | 0/30 | 0/30 |
| scroll+cough | 1780 / 1780 | 0/30 | 0/30 |
| scroll+fan | 820 / 820 | 0/30 | 0/30 |

This matches Freefall's published table ("Noise escape") in every row, which
checks that the harness measures what theirs does. Their notes say a shorter
quiet time alone cuts off `pause` and `trailing`; the next step ends the
request sooner only when the words so far already make a whole command.
