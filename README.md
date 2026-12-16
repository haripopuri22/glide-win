# glide-win

An unofficial Windows desktop app for [Freefall](https://github.com/walidboulanouar/freefall),
the open-source voice and screen agent. Talk to your PC, it clicks.

> glide-win is an independent project. It is not affiliated with or endorsed
> by the Freefall authors.

Freefall's repository has a Windows client for the command line; what
Windows lacks is the desktop app the Mac has. glide-win builds that app, with
its own brain written to be faster:

- **Its own brain, in Rust, in one process.** Freefall's design ideas are
  kept (each command line runs as soon as it is written, safety checks
  overlap the stream), and the time from the end of speech to the first
  action is cut where Freefall spends it: waiting for silence, transcribing
  after the speech, and the model's first token. Every speed claim is
  measured; see [BENCHMARKS.md](BENCHMARKS.md).
- **Capture, accessibility, input, Esc twice** come from Freefall's
  `freefall-windows` crate, pinned to one upstream commit in `Cargo.toml`.
- **The desktop app:** tray, hold-to-talk voice, the companion overlay,
  first-run setup, settings with keys in Windows Credential Manager, a Drive
  mode consent screen, and an installer.

## Status

Early. Until glide's own brain lands, `glide` is the Freefall Windows client
as one command and needs a Freefall brain running:

```powershell
# 1. Start a Freefall brain (from Freefall's MSI, or `freefall serve` from source)
& "C:\Program Files\Freefall\freefall-brain.cmd"

# 2. Run a task. Dry-run is the default: nothing is clicked or typed.
glide --text "Type Hello" --private notepad --mode background
glide --version
```

Esc twice stops everything.

## Roadmap

1. [x] Project, CI on `windows-latest`, `glide` command
2. [x] Offline benchmark that reproduces Freefall's end-of-speech numbers
3. [ ] Brain: streaming line runner, safety gate, providers with prompt
       caching and warm connections
4. [ ] Voice: transcribe while you speak, end the request as soon as the
       words make a whole command
5. [ ] Tray app: start the brain, type a task in a popover
6. [ ] Companion overlay and the Drive mode consent screen
7. [ ] MSI installer and first release

Each step lands as its own small pull request.

## Build

Rust 1.85 or later, on Windows (the MSVC toolchain):

```powershell
cargo test
cargo build --release   # target\release\glide.exe
cargo run --release --bin glide-bench
```

If build scripts fail with `LNK1104`, the checkout path is too long; clone to
a shorter folder or set `$env:CARGO_TARGET_DIR = "C:\gt"`.

## License

MIT, see [LICENSE](LICENSE). Freefall is MIT too; see [NOTICE](NOTICE).
