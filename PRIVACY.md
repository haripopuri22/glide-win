# Privacy policy

glide is an unofficial Windows desktop app for Freefall. This policy covers
the glide app: the tray, the `glide` command and the Freefall brain bundled
with it. It applies to every version of glide published at
https://github.com/haripopuri22/glide-win and through Windows Package Manager.

Last updated: 2027-01-01.

## In short

- glide has no servers and no account. Its author never receives your
  data: no telemetry, analytics or crash reports.
- glide sends your screen, your requests and your voice only to the AI
  providers **you** pick, with **your own** API keys.
- Everything else stays on your PC.

## What glide sends, and to whom

glide works by showing an AI model your screen and acting on its answer.
When you run a task:

| What | Sent to | When |
|---|---|---|
| Pictures of the screen you share (while a task runs), your typed or spoken request, and the steps so far | The model provider you chose: OpenAI, Anthropic, Google (Gemini), OpenRouter or DeepSeek. With Ollama, nothing leaves your PC. | While a task runs |
| The recording of what you said (push to talk, or after "Hey glide") | OpenAI, to turn speech into text | After each request you say |
| Live microphone audio and the shared screen | Google (Gemini Live) | Only while a Live session runs |

Those providers handle the data under their own terms and privacy policies,
under your account with them. glide sends nothing anywhere else.

The screen is shared only while a task or Live session runs. Windows draws a
yellow border around what is shared, and pressing Esc twice stops
everything.

## The microphone

- **Hold Ctrl+Space:** the microphone is open only while you hold the keys.
- **"Hey glide" (hands free, off unless you turn it on):** Windows' own
  speech engine listens for the wake phrase on your PC. Nothing is recorded
  or sent until it hears "Hey glide".

## What glide keeps on your PC

All in `%LOCALAPPDATA%\glide`, readable only by your Windows account:

- `settings.txt`: your choices (mode, model, switches).
- `logs\tasks.log`, `logs\brain.log`, `logs\agents.log`: what you asked,
  what glide did and how each task ended, for you to check and for
  troubleshooting. They contain your requests. They start over past a set
  size.
- `voice\`: each voice recording, deleted once it has been transcribed.

**API keys** are stored in Windows Credential Manager, under your Windows
account. glide never writes a key to a file or a log, and `glide doctor`
reads only key names, never their values.

glide saves no screenshots. It reads Chrome's list of profile names only to
open the profile you ask for.

## Removing your data

Uninstall glide from Settings > Apps, then delete the folder
`%LOCALAPPDATA%\glide`. To remove saved keys, open Credential Manager >
Windows Credentials and delete the entries glide added (their names start with `glide`), or run
`glide key forget NAME`. Data the AI providers received is governed by
their policies: see your account with each one.

## Children

glide is not directed at children under 13.

## Changes

Changes to this policy are made in this file, so its history on GitHub shows
every version.

## Contact

Open an issue: https://github.com/haripopuri22/glide-win/issues
