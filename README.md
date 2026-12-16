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

Early. `glide-tray.exe` puts glide in the tray: it starts the bundled brain,
shows how it is doing in the icon's tooltip and menu, and stops it on Quit
(right-click the icon). Only one runs at a time.

`glide brain` starts Freefall's brain on a free loopback port and
keeps it running until Ctrl+C; the brain ends with glide however glide ends.
It uses the brain bundled next to glide, or the one Freefall's own Windows
installer puts in Program Files, or the Python you pass:

```powershell
glide brain                                     # or: glide brain --python PATH\python.exe
# in another terminal, with the URL it prints. Dry-run is the default.
glide --brain ws://127.0.0.1:PORT/v1/session --text "Type Hello" --private notepad --mode background
glide --version
```

The brain needs a model key in its environment, for example
`$env:OPENROUTER_API_KEY`. Its log is `%LOCALAPPDATA%\glide\logs\brain.log`.
Esc twice stops everything.

## Roadmap

1. [x] Project, CI on `windows-latest`, `glide` command
2. [x] Start and stop Freefall's brain from glide
3. [x] Bundle the brain (embedded Python) with glide
4. [ ] Tray app
   - [x] Tray icon that starts and stops the brain
   - [ ] Popover to type a task
   - [ ] Mode and target app
5. [ ] Hold-to-talk voice
6. [ ] Companion overlay and the Drive mode consent screen
7. [ ] MSI installer and first release
8. [ ] Speed: patches to the bundled brain, measured against Freefall's
       own benchmarks

Each step lands as its own small pull request.

## Build

Rust 1.85 or later, on Windows (the MSVC toolchain):

```powershell
cargo test
cargo build --release   # target\release\glide.exe
```

To build glide with Freefall's brain next to it (PowerShell 7 and a Python
3.13 to run pip; CI does this on every pull request):

```powershell
pwsh packaging\bundle-brain.ps1 -HostPython py -HostPythonArgs -3.13   # packaging\out\glide-windows-x64.zip
```

If build scripts fail with `LNK1104`, the checkout path is too long; clone to
a shorter folder or set `$env:CARGO_TARGET_DIR = "C:\gt"`.

## License

MIT, see [LICENSE](LICENSE). Freefall is MIT too; see [NOTICE](NOTICE).
