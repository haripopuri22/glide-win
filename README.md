# glide-win

An unofficial Windows desktop app for [Freefall](https://github.com/walidboulanouar/freefall),
the open-source voice and screen agent. Talk to your PC, it clicks.

> glide-win is an independent project. It is not affiliated with or endorsed
> by the Freefall authors.

Freefall's brain (Python) already runs on Windows, and its repository has a
Windows client for the command line. What Windows lacks is the desktop app the
Mac has. glide-win builds that app on top of Freefall instead of forking it:

- **The brain** is Freefall's, unchanged. glide-win starts it and talks to it
  over the loopback WebSocket, like the Mac app does.
- **Capture, accessibility, input, Esc twice** come from Freefall's
  `freefall-windows` crate, pinned to one upstream commit in `Cargo.toml`.
- **glide-win adds** the tray app, hold-to-talk voice, the companion overlay,
  first-run setup, settings with keys in Windows Credential Manager, a Drive
  mode consent screen, and an installer.

## Status

Early. Today `glide` is the Freefall Windows client as one command:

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
2. [ ] Tray app: start the brain, type a task in a popover
3. [ ] Hold-to-talk voice
4. [ ] Companion overlay and the Drive mode consent screen
5. [ ] MSI installer and first release

Each step lands as its own small pull request.

## Build

Rust 1.85 or later, on Windows (the MSVC toolchain):

```powershell
cargo test
cargo build --release   # target\release\glide.exe
```

If build scripts fail with `LNK1104`, the checkout path is too long; clone to
a shorter folder or set `$env:CARGO_TARGET_DIR = "C:\gt"`.

## License

MIT, see [LICENSE](LICENSE). Freefall is MIT too; see [NOTICE](NOTICE).
