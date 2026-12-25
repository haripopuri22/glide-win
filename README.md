<h1 align="center">glide-win</h1>

<p align="center">
  <a href="https://github.com/haripopuri22/glide-win/actions/workflows/ci.yml"><img src="https://github.com/haripopuri22/glide-win/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <a href="https://github.com/haripopuri22/glide-win/releases/latest"><img src="https://img.shields.io/github/v/release/haripopuri22/glide-win?label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4" alt="Windows 10 or 11">
</p>

<p align="center"><b>Talk to your Windows PC, it clicks.</b></p>

<p align="center">
  Hold Ctrl+Space, say what you want, and glide does it in your apps: one look
  at the screen and one step at a time. Works with OpenAI, Anthropic, Gemini,
  OpenRouter, DeepSeek or Ollama on your own PC.
</p>

<p align="center"><img src="docs/assets/glide-demo.gif" width="720" alt="glide in Drive mode, asked to search for Alex and open the newest message: in a demo mail page in Chrome it types Alex into the search box, searches, and opens Alex Rivera's newest message, with no hands on the mouse."><br>
  <sub>Real run, 10 s, in a demo mail page with made-up people (no real inbox).</sub></p>

<p align="center"><img src="docs/assets/glide-gmail-terms.gif" width="720" alt="glide in Drive mode, asked to find Google's Terms of Service email and summarize it: in Gmail it has searched and opened Google's reminder, scrolls through it, and ends with its summary of what the email says."><br>
  <sub>Real run in Gmail: glide opens Google's Terms of Service reminder and sums it up (cropped to the email; no inbox shown).</sub></p>

<p align="center">
  <a href="https://github.com/haripopuri22/glide-win/releases/latest/download/glide-windows-x64.zip"><img src="https://img.shields.io/badge/Download-glide%20for%20Windows-0078D4?style=for-the-badge" alt="Download glide for Windows (zip)"></a><br>
  <sub>Check the zip against SHA256SUMS before you unpack it, as the <a href="docs/install-windows.md">install guide</a> shows.</sub>
</p>

One line in PowerShell (checks the SHA-256 before it installs anything, no
administrator rights):

```powershell
irm https://raw.githubusercontent.com/haripopuri22/glide-win/main/packaging/install.ps1 | iex
```

<p align="center"><img src="docs/assets/how-glide-works.svg" width="720" alt="You speak or type to the glide tray app. Each task runs as a glide process that trades screenshots for commands with Freefall's brain, which asks your AI model; glide carries the commands out on Windows."></p>

glide is a Windows tray app built on
[Freefall](https://github.com/walidboulanouar/freefall)'s open-source brain.

> glide-win is an independent, unofficial project. It is not affiliated with
> or endorsed by the Freefall authors.

## Quick start

1. **Install.** Windows 10 (2004 or later) or 11, 64-bit: run the line
   above in PowerShell, or check and unpack the download as the
   [install guide](docs/install-windows.md) shows.

2. **Add a model.** Right-click the glide icon by the clock, then
   **Model and key...**: pick a provider, paste its key, **Save**. No key?
   Pick **Ollama** (free, on your PC) or the scripted **Demo**.
3. **Ask.** Left-click the icon and pick **Drive** (glide starts in
   **Dry run**, which only plans, and keeps the mode you pick). Then hold
   **Ctrl+Space** and say "open Notepad and write a shopping list", or type
   it and press **Run**.

Something not working? `glide doctor` says what is missing and how to fix it.
The **[install guide](docs/install-windows.md)** covers the zip, building from
source, the first open of an unsigned app, keys, permissions, Claude Code and
uninstalling.

## Four modes, as in Freefall

| Mode | What glide does | Good for |
|---|---|---|
| **Dry run** | Plans each step on your real screen and clicks nothing | Trying a request safely |
| **Guide** | Explains and points at things; never acts | "Where is the Wi-Fi setting?" |
| **Background** | Clicks and types inside one app (named in the App box) while you keep working in another | Filling a form in Notepad while you read mail |
| **Drive** | Uses your real mouse and keyboard, across as many apps as the task needs | "Open Chrome, find the latest mail from Alex" |

Drive asks once whether glide may use your mouse and keyboard, asks again
before a step that sends, deletes or closes an app (the box counts down
five minutes; no answer means no). A plain Enter in a text box (a search)
runs without asking; to have it ask too, since in a chat box Enter sends,
tick **Ask before Enter in text boxes** in the tray menu. Ctrl+Enter,
buttons named Send, Delete or Pay, Enter where glide cannot see what has
focus, and steps the safety check scores risky always ask, unless you
turn every box off: `confirm=never` in `%LOCALAPPDATA%\glide\settings.txt`
lets glide send, delete, pay and close apps without asking (each such step
is written to the task's output). Only Esc twice stops a wrong step then. With the whole screen shared, it never types into a terminal or
a launcher that runs what is typed. **Esc twice stops everything.**

## Models

| Provider | Default model | Key |
|---|---|---|
| OpenAI | `gpt-6-luna` | `OPENAI_API_KEY` |
| Anthropic | `claude-haiku-5-5` | `ANTHROPIC_API_KEY` |
| Gemini | `gemini-3.1-flash-lite` | `GEMINI_API_KEY` |
| OpenRouter | `google/gemini-3.1-flash-lite` | `OPENROUTER_API_KEY` |
| DeepSeek | `deepseek-flash` | `DEEPSEEK_API_KEY` |
| Ollama, on this PC | `qwen2.5vl:7b` | none: `ollama pull qwen2.5vl:7b` |
| Demo, offline | scripted | none |

Any model of a provider works: type it in **Model and key...**. Keys go to
Windows Credential Manager (or `glide key set NAME` from a terminal), never to
a file or log; one set in your environment wins. Speech is transcribed by
OpenAI, so talking needs `OPENAI_API_KEY` whatever the model. Claude Pro and
Max plans cannot be the model: Freefall needs an API key.

## What else it does

- **Hands-free:** turn on **Listen for "Hey glide"** in the tray menu and say
  "Hey glide, open Notepad"; pick **Drive** once first (glide keeps the mode
  and app of your last task). Windows' own speech engine listens for the wake
  phrase offline; only what follows it is sent. Spoken requests queue (up to
  3) behind a running task. After a spoken task is done and glide has
  stopped speaking, it listens about 8 s for a follow-up: just say "now open
  the second one", no "Hey glide" needed.
- **Live mode (preview):** a spoken conversation with a real-time model that
  sees the screen, as in Freefall: right-click the icon, **Talk with Live
  (preview)**, with `GEMINI_API_KEY` saved. It uses the mode and app picked
  in the pop-up (Drive lets it act); Esc twice, or **Stop** in the pop-up,
  ends it. "Hey glide" and Ctrl+Space wait while it runs: Live is listening. From a terminal:
  `glide live --mode guide`. It answers aloud about a second after you stop talking and shows
  both sides as text; Esc twice ends it. On speakers glide does not listen
  while it speaks; with headphones, `--headphones` lets you talk over it.
- **Follow-ups:** glide remembers your last six tasks for 30 minutes, so
  "reply to that one" works after "find the latest mail from Alex".
- **Hear the answer:** replies are said aloud in Windows' own voice; turn it
  off with **Say glide's replies aloud**.
- **See where it acts:** a small ring marks each click (orange) or keystroke
  (blue) before it happens. It never takes the focus and the brain never sees
  it.
- **Open and close apps by name:** "open Weather", "close Calculator",
  Settings pages ("About your PC").
- **Let Claude Code use it:** turn on **Let Claude Code and other agents use
  glide**, then `claude mcp add glide -- "<glide folder>\glide.exe" mcp`.
  Claude Code gets Freefall's MCP tools (observe, run_task, act, ...) through
  glide, starting in dry run.
- **Long tasks:** a task may run 5 minutes and 10 model steps in Drive.
  Every step is logged in `%LOCALAPPDATA%\glide\logs\tasks.log` with where
  its time went, as in `c_4 ok=true (brain 2.3 s, here 0.4 s)`: waiting for
  the model, then running on your PC. A task that failed also gets the
  brain's log from while it ran, which says why.

## How it is built

glide builds the desktop app the Mac has on top of Freefall instead of
forking it:

- **The brain** is Freefall's Python server, bundled with its own Python and
  three small patches for Windows
  ([packaging/brain-patches](packaging/brain-patches/README.md)). glide starts
  it and talks to it over the loopback WebSocket, as the Mac app does.
- **Capture, accessibility, input and Esc twice** come from Freefall's
  `freefall-windows` crate, pinned to one upstream commit, and its client
  core, vendored with the changes listed in
  [vendor/freefall-client-core/PATCH.md](vendor/freefall-client-core/PATCH.md).
- **glide adds** the tray app, voice, Drive across apps, the marker, the
  model window, the MCP switch, the installer and a regression suite that
  runs on a real Windows desktop.

## From a terminal

The brain's log is `%LOCALAPPDATA%\glide\logs\brain.log`; the tray menu opens it.

```powershell
glide brain [--model openai:gpt-6-luna]        # prints the brain's URL; Ctrl+C stops it
glide --brain ws://127.0.0.1:PORT/v1/session --text "Type Hello" --private notepad --mode background
glide --brain ws://127.0.0.1:PORT/v1/session --text "Open Calculator" --mode drive --drive-consent
glide talk --record 5 --brain ws://127.0.0.1:PORT/v1/session   # or --wav FILE.wav
glide doctor                                   # what is missing, and how to fix it
glide mic                                      # check the microphone
glide key set OPENAI_API_KEY                   # save a key (pasted, not shown); key list, key forget NAME
glide app --brain ws://127.0.0.1:PORT/v1/session   # stay connected for other agents
glide mcp                                      # Freefall's MCP server, for Claude Code
glide live --mode guide                        # Live mode (preview): talk, it sees the screen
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
10. [x] Freefall's providers and saved keys, chosen in a tray window (1.0.7, 1.0.8)
11. [ ] Onboarding on first open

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

Two more tiers run on request: `-Tier long` pushes requests of many steps
to their limits (typed: chained requests, scrolling to the end, eight searches in a
row; results in [benchmarks/long-tasks.md](benchmarks/long-tasks.md)), and
`-Tier live` asks Live mode a question about the fixture (needs
`GEMINI_API_KEY`).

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
