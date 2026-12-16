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

Early, but usable. Run `glide-tray.exe`: glide sits in the tray, by the clock,
and starts the bundled brain.

- **Type a task:** left-click the icon. Pick a mode: **Dry run** shows what
  glide would do; **Guide** explains and points, never acts; **Background**
  clicks and types inside one app, named in the App box (for example
  `notepad`). Naming an app also shares only that app's windows.
- **Say a task:** hold **Ctrl+Space**, talk, let go. The popover shows what the
  brain heard and what it does, with the same mode and app.
- **Pick the model:** right-click the icon, **Model**. A model is offered when
  its key is in your environment (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`,
  `GEMINI_API_KEY`, `OPENROUTER_API_KEY`); **Demo** runs offline. Speech is
  transcribed by OpenAI by default, so voice needs `OPENAI_API_KEY`.
- **Stop:** Esc twice stops everything; **Quit glide** stops the brain too.

The brain's log is `%LOCALAPPDATA%\glide\logs\brain.log`; the menu opens it.

From a terminal:

```powershell
glide brain [--model openai:gpt-6-luna]        # prints the brain's URL; Ctrl+C stops it
glide --brain ws://127.0.0.1:PORT/v1/session --text "Type Hello" --private notepad --mode background
glide talk --record 5 --brain ws://127.0.0.1:PORT/v1/session   # or --wav FILE.wav
glide mic                                      # check the microphone
glide --version
```

## Roadmap

1. [x] Project, CI on `windows-latest`, `glide` command
2. [x] Start and stop Freefall's brain from glide
3. [x] Bundle the brain (embedded Python) with glide
4. [x] Tray app: icon, popover to type a task, model, mode and target app
5. [x] Hold-to-talk voice (Ctrl+Space)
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
