# Install glide on Windows

glide is an unofficial Windows app for [Freefall](https://github.com/walidboulanouar/freefall),
the open-source voice and screen agent. It is not affiliated with or endorsed
by the Freefall authors. This guide follows Freefall's own
[Mac install guide](https://github.com/walidboulanouar/freefall#install) step for step.

Windows 10 version 2004 or later, or Windows 11, on a 64-bit x64 PC. No
administrator rights are needed: glide installs for your account only, and
it brings its own Python (the brain), so you install nothing else.

## Install

**One line in PowerShell.** It checks the download's SHA-256 against the
release's `SHA256SUMS` before it installs anything. That catches a broken or
incomplete download; it cannot catch a release replaced on GitHub, because
both files come from the same release. Code signing will cover that later.

```powershell
irm https://raw.githubusercontent.com/haripopuri22/glide-win/main/packaging/install.ps1 | iex
```

It puts glide in `%LOCALAPPDATA%\Programs\glide`, adds **glide** to the Start
menu, and starts it. Running it again installs the latest release over the old
one: it closes a running glide, moves the old install aside, and deletes it
only once the new one is in place. If something holds the folder open (a
terminal `cd`'d into it, say), it changes nothing and says so. To read the script before running it,
open [packaging/install.ps1](../packaging/install.ps1).

Optional settings for the script, as environment variables:

| Variable | Effect |
|---|---|
| `GLIDE_INSTALL_DIR` | install somewhere else: a new or empty folder, or an earlier glide install (it refuses a folder with other files) |
| `GLIDE_NO_OPEN=1` | do not start glide when done |
| `GLIDE_NO_SHORTCUT=1` | do not add glide to the Start menu |

**Or download the zip** from the
[releases page](https://github.com/haripopuri22/glide-win/releases/latest):
`glide-windows-x64.zip` and `SHA256SUMS`. Check it, then unpack it anywhere:

```powershell
(Get-FileHash .\glide-windows-x64.zip -Algorithm SHA256).Hash.ToLower()   # must equal the line in SHA256SUMS
Expand-Archive .\glide-windows-x64.zip "$env:LOCALAPPDATA\Programs\glide"
& "$env:LOCALAPPDATA\Programs\glide\glide-tray.exe"
```

**Or build it from source.** You need Rust (the MSVC toolchain, through
[rustup](https://rustup.rs)), PowerShell 7 and Python 3.13 to run pip:

```powershell
git clone https://github.com/haripopuri22/glide-win; cd glide-win
pwsh packaging\bundle-brain.ps1 -HostPython py -HostPythonArgs -3.13   # packaging\out\glide-windows-x64.zip
```

The script builds glide, downloads Python and the brain's dependencies pinned
by hash, and ends with a smoke test. Unpack the zip it makes, as above.

**First open of a download.** glide is not code-signed yet:

1. If Windows says **Windows protected your PC** (SmartScreen), click **More
   info**, then **Run anyway**. Once is enough.
2. If **Smart App Control** is on, Windows runs only signed apps and blocks
   glide; there is no per-app exception. Build glide yourself, or wait for a
   signed release.

The one-line installer does not get the SmartScreen prompt: files it
downloads itself carry no "downloaded from the internet" mark. It checks them
against `SHA256SUMS` instead, which, as above, guards against a broken
download, not a replaced release.

## First run

glide sits in the **tray**, by the clock (click **^** if Windows hides it). It
starts its brain, Freefall's, and the icon says when the brain is ready.

On a new install glide opens **glide: get started**, three steps with a
button each: **Model and key...** (it says whether a real model is set or
glide runs the scripted demo), **Listen for "Hey glide"**, and **Open glide**
with a first task to try. It opens once; open it again from the tray menu,
**Get started...**. The steps below say the same at more length.

1. **No key yet?** Right-click the icon, **Model**, **Demo**. Demo is a
   scripted model with no key and no network. Then left-click the icon, type
   anything, and press **Run**: a **dry run** plans each step on your real
   screen and clicks nothing.
2. **Add a model key.** Right-click the icon, **Model and key...**: pick the provider (OpenAI, Anthropic, Gemini, OpenRouter,
   DeepSeek, or Ollama on this PC with no key), keep or change the model,
   paste the key and press **Save**. glide keeps the key in Windows
   Credential Manager (this PC, your Windows account only), hands it only to
   the brain, never to a file or log, and restarts the brain with it. From a
   terminal instead:

   ```powershell
   & "$env:LOCALAPPDATA\Programs\glide\glide.exe" key set OPENAI_API_KEY   # paste the key; it is not shown
   ```

   `glide key list` says which are saved; `glide key forget OPENAI_API_KEY`
   removes one. A key set in your environment works too, and wins over a
   saved one:
   `[Environment]::SetEnvironmentVariable("OPENAI_API_KEY", "sk-...", "User")`.

   A key saved in the window is used at once. One saved from a terminal or
   set in the environment reaches the brain after **Quit glide** and opening
   glide again from the Start menu. The **Model** menu offers each provider whose key is set:
   `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`,
   `OPENROUTER_API_KEY` or `DEEPSEEK_API_KEY`. **Ollama** needs no key: install
   it from ollama.com, run `ollama pull qwen2.5vl:7b` (a model that can see
   the screen), and pick it. Speech is transcribed by OpenAI by default, so
   talking needs `OPENAI_API_KEY` whatever the model.

To try the same demo from a terminal:

```powershell
cd "$env:LOCALAPPDATA\Programs\glide"
.\glide.exe brain --model fake:demo          # prints the brain's URL; leave it running
.\glide.exe --brain ws://127.0.0.1:PORT/v1/session --text hi   # in a second terminal
```

**Something not working?** Run the doctor. It checks Windows, the bundled
brain, which model glide will use and whether its key is set where the tray
can see it, the voice key, the microphone (privacy switches and device),
whether glide is running, Ctrl+Space, and Smart App Control, then lists what
to fix in plain words, with the exact Settings page to open. It reads only
names, never a key's value:

```powershell
& "$env:LOCALAPPDATA\Programs\glide\glide.exe" doctor
```

**Start glide when you sign in** (optional): press Win+R, type
`shell:startup`, and copy the **glide** shortcut from the Start menu into that
folder.

## Use it

**Talk: hold Ctrl+Space** from any app, and let go when you are done. The
popover shows what the brain heard and what it does. Or left-click the icon
and type. If another app already uses Ctrl+Space, the tray menu says so. To
give Ctrl+Space back, turn off **Hold Ctrl+Space to talk** in the tray menu
(saved as `talk_key=off`); hands-free and typing still work.

**Hands-free: say "Hey glide".** Right-click the icon and turn on **Listen
for "Hey glide" (on this PC)**. Then say, in one breath or with a short pause,
"Hey glide, open Notepad". glide shows **listening...** when it hears "Hey
glide" alone, and waits a few seconds for what to do. Spoken tasks run in the
mode picked in the popover: pick **Drive** for glide to open, click and type
on its own. glide keeps the mode and app of your last task for the next time
it starts. Windows' own speech engine listens for the wake phrase, on your PC;
only what you say after it is sent, as a held Ctrl+Space would send it.
**Follow-ups:** after a spoken task is done, once glide has stopped
speaking, it shows **listening for a follow-up...** for about 8 seconds:
say the next step ("now open the second one") with no "Hey glide". The
brain sees your recent tasks, so "it" and "that one" work. Say nothing and
it goes back to waiting for "Hey glide"; speech in the room then counts as
a request too. A typed task, a Live conversation, or a task that was
stopped or failed is not followed by this.
It needs Windows' English (United States) speech language
(`start ms-settings:speech`); `glide doctor` says whether it is there. Drive
still asks, in a box, before a step that closes, sends or deletes; the
box's title counts down the five minutes you have, and no answer means no.
A plain Enter in a text box runs without asking, so a search goes on by
itself. glide cannot tell a search box from a chat box, where Enter sends:
tick **Ask before Enter in text boxes** in the tray menu to have it ask
there too (Ctrl+Enter, a Send, Delete or Pay button, and an Enter where
glide cannot see what has focus always ask, unless every box is off, below; the switch is greyed while a task or Live runs, since changing
it starts the brain again). As with
any smart speaker, glide cannot tell your voice from another's: with Drive
picked, anyone in the room, or a video or call playing aloud, can start a task
by saying "Hey glide". Turn listening off, or pick Dry run, when that matters.

**Replies, aloud.** What the brain says to you (an answer in Guide, a word
along the way) is said in Windows' own voice, on your PC, and shown in the
popover. While glide speaks, and for two seconds after, hands-free sets aside
what the microphone hears, which is most likely glide. A dry run's replies
begin with "Dry run": nothing they say was done. **Stop**, **Esc** in the
popover, "Hey glide", holding Ctrl+Space, or a new task quiets glide; the
rest of that task's replies are then shown, not said. Turn it off with **Say glide's replies aloud** in the tray menu
(saved as `replies=silent`).

**Four modes.** Pick one in the popover.

| Mode | What it does | Your pointer | When you press Esc twice |
|---|---|---|---|
| Dry run | Plans every step on your real screen and posts nothing. | untouched | everything stops |
| Guide | Answers how-to questions in words; never clicks or types. | untouched | everything stops |
| Background | Clicks and types inside one app, named in the App box (for example `notepad`), by sending input to that app only. Another app can stay in front. | never moves | everything stops |
| Drive | Uses the real mouse and keyboard, across as many apps as the task needs. Asks once before it starts, and again before a step that closes, sends or deletes. With the whole screen shared, it never types into a terminal or a launcher (Run, Start search, File Explorer). | moves | everything stops |

Naming an app in the App box also limits what glide **shares** to that app's
windows (Private mode). Without one, glide shares your whole main display.
Windows draws a **yellow border** around whatever is shared, for as long as it
is shared.

Before each click or keystroke, glide shows a small ring where it is about to
act: orange for a click, blue for typing, grey for a move. The ring never
takes the focus, lets your clicks through, and is left out of what the brain
sees.

**Esc twice** within a second stops everything, in every mode. It may not
reach glide while a window running as administrator has focus: click another
window first.

**No boxes at all (full takeover).** Add the line `confirm=never` to
`%LOCALAPPDATA%\glide\settings.txt` and start glide again. Every step then
runs without asking, sending, deleting, paying and closing apps included;
each one is written to the task's output as `ran without asking`. Use it
only on your own PC and accounts: a misheard request, or a page or email
written to steer the model, can then send or delete with nothing to stop
it but **Esc twice**. Remove the line to have the boxes back. glide still
never types into a terminal or a launcher with the whole screen shared,
and never sends keys to a window that is not in front.

**Chrome in one of your profiles.** Say which one: "open Chrome in my
Work profile". glide starts Chrome in that profile, with no "Who's using
Chrome?" page, finding it by the name Chrome shows. A name Chrome does not
have is answered with the names it does have.

## Permissions

Windows asks for less than macOS:

| What | Why | Where |
|---|---|---|
| Microphone | hold-to-talk, open only while Ctrl+Space is held; always open while **Listen for "Hey glide"** is on | Settings > Privacy & security > Microphone > **Let desktop apps access your microphone** |
| Screen capture | frames for the model | no permission; the yellow border shows what is shared |
| Input | Background clicks and typing | no permission; Windows does not let glide act in apps running as administrator |

`glide mic` records three seconds and says whether it heard anything, so you can
check the microphone from a terminal.

## Use it from Claude Code (MCP)

glide carries Freefall's MCP server, so Claude Code, Codex, Cursor or any MCP
client can look at your screen and run tasks through glide:

1. In the tray menu, turn on **Let Claude Code and other agents use glide**.
   glide then keeps a session open to its brain, in dry run, sharing your main
   display. The menu says when agents can see your screen. It pauses while a
   task of yours runs, and Esc twice ends it.
2. Register glide once:

   ```powershell
   claude mcp add glide -- "$env:LOCALAPPDATA\Programs\glide\glide.exe" mcp
   ```

Claude Code then has Freefall's tools: `freefall_observe`, `freefall_run_task`,
`freefall_act`, `freefall_decide`, `freefall_stop`, `freefall_set_mode` and
more. With observe and act, Claude Code does the thinking on your own Claude
plan; `freefall_run_task` uses the model picked in glide. If glide is not
running, the MCP server only sees the screen itself, in dry run.

## Files

| Path | What |
|---|---|
| `%LOCALAPPDATA%\Programs\glide` | glide, glide-tray and the brain |
| `%LOCALAPPDATA%\glide\settings.txt` | the model you picked and whether agents may use glide; never keys |
| `%LOCALAPPDATA%\glide\logs\brain.log` | the brain's log (tray menu: **Open the brain's log**) |
| `%LOCALAPPDATA%\glide\logs\agents.log` | the agents' session (tray menu: **Open the agents' log**) |
| `%LOCALAPPDATA%\glide\logs\tasks.log` | every task: what was asked (what the brain heard, for a spoken one), its lines (each step with how long it waited for the brain and ran on your PC), how it ended, and why a failed one stopped. It stays on your PC until it passes 1 MiB, then is kept once more as `tasks.old.log`: delete both to clear it, and do not say or type a password as a task |
| `%LOCALAPPDATA%\glide\voice` | a recording, only until its task ends |

## Uninstall

1. **Quit glide** from the tray menu.
2. Delete `%LOCALAPPDATA%\Programs\glide`, the **glide** shortcut in the Start
   menu (and in `shell:startup` if you added it) and `%LOCALAPPDATA%\glide`.
3. If you added glide to Claude Code: `claude mcp remove glide`.
4. Remove your model keys if you no longer want them:
   `[Environment]::SetEnvironmentVariable("OPENAI_API_KEY", $null, "User")`.

## What leaves your computer

glide and its brain run on your PC and talk over loopback only. During a task
the brain sends what the model needs (the shared frames, your words, and your
recording to the speech-to-text provider) to the provider of the model you
picked, with your key. Demo sends nothing. With **Listen for "Hey glide"** on,
Windows' speech engine hears the microphone on your PC, offline; glide keeps
and sends only what was said with the wake phrase, or right after it. Freefall's
[What leaves your computer](https://github.com/walidboulanouar/freefall#what-leaves-your-computer)
describes the brain's side in full.
