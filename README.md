# glide-win

An unofficial Windows desktop app for [Freefall](https://github.com/walidboulanouar/freefall),
the open-source voice and screen agent. Talk to your PC, it clicks.

> glide-win is an independent project. It is not affiliated with or endorsed
> by the Freefall authors.

Freefall's brain (Python) already runs on Windows, and its repository has a
Windows client for the command line. What Windows lacks is the desktop app the
Mac has. glide-win builds that app on top of Freefall instead of forking it:

- **The brain** is Freefall's, with three small patches for Windows
  ([packaging/brain-patches](packaging/brain-patches/README.md)). glide-win
  starts it and talks to it over the loopback WebSocket, like the Mac app does.
- **Capture, accessibility, input, Esc twice** come from Freefall's
  `freefall-windows` crate, pinned to one upstream commit in `Cargo.toml`.
- **glide-win adds** the tray app, typed and spoken tasks (hold Ctrl+Space),
  Drive across several apps, multitasking in Background, a marker where glide
  is about to act, a switch that lets Claude Code and other MCP clients work
  through glide, a one-line installer, and a regression suite that runs on a
  real Windows desktop.

## Install

Windows 10 (2004 or later) or 11, 64-bit. No administrator rights; the brain's
Python comes with glide. In PowerShell:

```powershell
irm https://raw.githubusercontent.com/haripopuri22/glide-win/main/packaging/install.ps1 | iex
```

It checks the download against the release's `SHA256SUMS` before installing
anything (that catches a broken download, not a replaced release; glide is not
code-signed yet). **[The install guide](docs/install-windows.md)** covers the zip,
building from source, the first open of an unsigned app, keys, permissions,
Claude Code and uninstalling.

## Status

Early, but usable. glide sits in the tray, by the clock, and starts the
bundled brain.

- **Type a task:** left-click the icon. Pick a mode: **Dry run** shows what
  glide would do; **Guide** explains and points, never acts; **Background**
  clicks and types inside one app, named in the App box (for example
  `notepad`), while you keep working in another; **Drive** uses your real
  mouse and keyboard, across as many apps as the task needs ("open
  Calculator, work out 125 plus 375, then type the answer into Notepad").
  Naming an app also shares only that app's windows.
- **Drive asks first:** the first time, a box asks whether glide may use your
  mouse and keyboard. During a task, keep your hands off them. glide asks
  again before a step that closes an app, sends or deletes; no answer in time
  means no. With the whole screen shared, it never types into a terminal or
  into a launcher that runs what is typed (Run, Start search, File Explorer).
- **Say a task:** hold **Ctrl+Space**, talk, let go. The popover shows what the
  brain heard and what it does, with the same mode and app. Only use your
  voice? Turn off **Hold Ctrl+Space to talk** in the tray menu and say
  "Hey glide" instead.
- **Hands-free:** turn on **Listen for "Hey glide"** in the tray menu, pick
  **Drive** once (glide keeps the mode and app of your last task), and say "Hey glide, open
  Notepad". Windows' own speech engine
  listens for the wake phrase offline; only what follows it is sent.
- **Hear the answer:** glide says its replies aloud in Windows' own voice
  ("Alex sent it"). Turn it off with **Say glide's replies aloud** in
  the tray menu.
- **Pick the model and paste its key:** right-click the icon, **Model**,
  **Model and key...**: choose the provider, type the model (or keep its
  default) and paste the key. The key goes to Windows Credential Manager and
  the brain restarts with it. Or pick from the **Model** menu: OpenAI, Anthropic,
  Gemini, OpenRouter, DeepSeek, Ollama (on this PC, no key) or the offline
  Demo, as in Freefall for Mac. A provider is offered when its key is saved in
  glide (`glide key set OPENAI_API_KEY`, kept in Windows Credential Manager)
  or set in your environment (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`,
  `GEMINI_API_KEY`, `OPENROUTER_API_KEY`, `DEEPSEEK_API_KEY`). Speech is
  transcribed by OpenAI by default, so voice needs `OPENAI_API_KEY`.
- **See where it acts:** before each click or keystroke a small ring shows
  the spot: orange for a click, blue for typing. It never takes the focus and
  the brain never sees it.
- **Let Claude Code use it:** turn on **Let Claude Code and other agents use
  glide** in the tray menu, then `claude mcp add glide -- "<glide folder>\glide.exe" mcp`.
  Claude Code gets Freefall's MCP tools (observe, run_task, act, ...) through
  glide, starting in dry run.
- **Open and close apps by name:** "open Weather", "close Calculator". glide
  opens desktop and Store apps, and Settings pages by name ("About your PC").
- **Stop:** Esc twice stops everything; **Quit glide** stops the brain too.

The brain's log is `%LOCALAPPDATA%\glide\logs\brain.log`; the menu opens it.
Every task the tray runs is written to `%LOCALAPPDATA%\glide\logs\tasks.log`:
what was asked, each line, how it ended, and for a task that failed, the
brain's log from while it ran, which says why (a refused step, a denied
click). Each step's line ends with where its time went, as in
`c_4 ok=true (brain 2.3 s, here 0.4 s)`: waiting for the brain (its model,
its checks, a fresh look at the screen), then running on your PC.

From a terminal:

```powershell
glide brain [--model openai:gpt-6-luna]        # prints the brain's URL; Ctrl+C stops it
glide --brain ws://127.0.0.1:PORT/v1/session --text "Type Hello" --private notepad --mode background
glide --brain ws://127.0.0.1:PORT/v1/session --text "Open Calculator" --mode drive --drive-consent
glide talk --record 5 --brain ws://127.0.0.1:PORT/v1/session   # or --wav FILE.wav
glide doctor                                   # what is missing, and how to fix it
glide mic                                      # check the microphone
glide app --brain ws://127.0.0.1:PORT/v1/session   # stay connected for other agents
glide mcp                                      # Freefall's MCP server, for Claude Code
glide --version
```

## Roadmap

1. [x] Project, CI on `windows-latest`, `glide` command
2. [x] Start and stop Freefall's brain from glide
3. [x] Bundle the brain (embedded Python) with glide
4. [x] Tray app: icon, popover to type a task, model, mode and target app
5. [x] Hold-to-talk voice (Ctrl+Space)
6. [x] Marker overlay where glide acts
   - [x] Drive mode with consent, across several apps
         ([#16](https://github.com/haripopuri22/glide-win/pull/16))
7. [x] Claude Code and other agents through MCP (`glide app`, `glide mcp`,
       the tray switch)
8. [x] One-line installer and first release (0.1.0); 1.0.0 once the desktop
       suite proved the version 1 bar (33 of 33 cases)
9. [ ] Speed: patches to the bundled brain, measured against Freefall's
       own benchmarks (baselines: [brain](benchmarks/brain-speed.md), [client](benchmarks/client-speed.md))

Each step lands as its own small pull request.

## Testing on a real desktop

`tests/desktop/run.ps1` is glide's regression suite: every request is spoken
(Windows' own voice), and the results come from the apps themselves. It holds
glide to Freefall's own live benchmark (its fixture scenarios, rebuilt as a
Windows app in `examples/glide_fixture.rs`) and goes beyond it with real
Windows apps (open, precise clicks, close by name, typing in Notepad, several
apps in one task, multitask), safety cases (Esc twice, "No" keeps the app, dry
run and Guide change nothing, no typing into a terminal, a password never
leaves the PC) and more apps (Clock, Paint, Character Map, File Explorer, Edge,
Settings, Weather). It drives your real mouse and keyboard, needs a model key,
and touches only windows it opened itself.

```powershell
cargo build --release --examples
powershell -NoProfile -File tests\desktop\run.ps1 -Glide <folder with glide.exe> -Tier fixture,apps,safety,others
```

Hands-free has two checks of its own. `tests\desktop\wake_probe.ps1` runs
Windows' speech engine over Windows' voices with glide's wake grammar (no
model, no key). `tests\desktop\hands_free.ps1` starts the tray with
hands-free on and a spoken WAV in place of the microphone, in Dry run, and
checks what the brain heard: "Hey glide, open Notepad", "Hey glide", a pause,
"Open Notepad", and near-sounding speech that must run nothing. It needs an
installed glide (or the release zip unpacked) and `OPENAI_API_KEY`, and it
never moves the mouse or types.

```powershell
powershell -NoProfile -File tests\desktop\hands_free.ps1 -Glide "$env:LOCALAPPDATA\Programs\glide"
```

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
