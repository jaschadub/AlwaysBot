# AlwaysBot

A local, always-on desktop AI buddy that you name yourself. It remembers you
across sessions, can stay quiet when you ask, and runs inside
[Symbiont](https://symbiont.dev) so you decide what it may touch on your
machine.

> **Status: early.** The brains, memory, do-not-disturb, personality and text
> chat work today, and the bot has a face in the terminal and in a small
> desktop window. Voice (wake word,
> speech recognition, speech output) is built but new and little tested on
> real hardware.
> See [Roadmap](#roadmap).

## How it fits together

```
you ─► AlwaysBot (name, memory, do-not-disturb, moods)
            │
            ▼
         a brain ──► Symbiont agent ──► model (local or API)
            │              └─► tools, gated by your policies and audited
            ├──────► any OpenAI-compatible endpoint (Ollama, LM Studio, cloud)
            └──────► a coding agent: Claude Code, Codex or Cursor
```

AlwaysBot is the body. The brain is pluggable:

| Brain | What it is | Tools |
|---|---|---|
| `symbiont` (default) | An agent in a local Symbiont 3.0 runtime | Yes, under your policies |
| `direct` | An OpenAI-compatible endpoint, such as a local Ollama | No |
| `claude-code` | The `claude` command line | Whatever the agent allows |
| `codex` | The `codex` command line | Whatever the agent allows |
| `cursor` | The `cursor-agent` command line | Whatever the agent allows |

## Quick start

Requires Rust 1.82 or newer. Linux is the supported platform for now. The
build needs ALSA headers, CMake and Clang:

```sh
sudo apt install libasound2-dev cmake clang     # Debian/Ubuntu names
cargo install --locked --path crates/alwaysbot-cli

alwaysbot init                 # name your bot, pick a brain
alwaysbot doctor               # see what is missing
alwaysbot chat                 # talk to it in the terminal
alwaysbot face                 # or give it a face
```

### With a local model, no Symbiont

```sh
ollama pull gemma4:12b
alwaysbot init --name Pixel --brain direct
alwaysbot chat
```

The default local model is `gemma4:12b` (about 8 GB to download, supports
tools). Change it under `[brain.direct]` in the configuration:

| Your machine | Model |
|---|---|
| No GPU, or under 8 GB of memory to spare | `gemma4:e2b` |
| 8 GB GPU or a 16 GB laptop | `gemma4:e4b` |
| 12 GB GPU or more (default) | `gemma4:12b` |
| 24 GB GPU | `gemma4:26b` or `qwen3.8:27b` |

### Inside Symbiont

Requires [`symbi`](https://github.com/ThirdKeyAI/symbiont) 3.0 and its Linux
Landlock prerequisites (`symbi doctor` checks them).

```sh
alwaysbot init --name Pixel --brain symbiont
alwaysbot symbiont init        # creates the project with the bot's agent, tools and policy

cd "$(alwaysbot symbiont path)"
export ALWAYSBOT_SYMBIONT_TOKEN="$(openssl rand -hex 24)"
symbi up --http.token "$ALWAYSBOT_SYMBIONT_TOKEN"
```

Then, in another terminal with the same `ALWAYSBOT_SYMBIONT_TOKEN`:

```sh
alwaysbot chat
```

Symbiont picks its model from its usual environment variables. For a local
Ollama: `OPENAI_API_KEY=ollama`, `OPENAI_BASE_URL=http://localhost:11434/v1`,
`CHAT_MODEL=gemma4:12b`.

## The face

```sh
alwaysbot face
```

```
       ▄▀▀▀▄     ▄▀▀▀▄
       ▀   ▀     ▀   ▀

            ╰───╯
          Pixel · happy
```

Two eyes and a mouth that follow the bot's mood: it looks around while it
thinks, moves its mouth while it answers, blinks, does its tricks, gets drowsy
when you leave it alone and wakes with a start when you come back. Start
typing and the face makes room for a chat; the last answer stays under the
face when the chat is closed.

| Key | What it does |
|---|---|
| any letter | opens the chat and starts a message |
| Enter | sends the message |
| Tab | opens or closes the chat |
| Esc | stops a reply that is taking too long, or closes the chat |
| PgUp / PgDn | scrolls the chat |
| Ctrl+D | turns do-not-disturb on or off |
| Ctrl+C | quits |

Once [voice](#voice) is set up, the face hears and speaks too: say the wake
word and it looks at you, listens, thinks and answers out loud, with its mouth
moving while it talks. Typed questions are answered out loud as well.

| Key | With voice |
|---|---|
| Ctrl+L | listen now, without the wake word |
| Ctrl+O | microphone and voice off, or on again |
| Esc | stop talking or listening |

`alwaysbot face --no-voice` keeps it silent; `alwaysbot face --voice` insists
on voice and says what is missing. Do-not-disturb turns the wake word and the
voice off but leaves typing alone.

### On the desktop

```sh
cargo run --release -p alwaysbot-desktop
```

The same face as a small window that stays on top of your other windows:
no frame, just the head. Drag it where you like. It shows the same moods and
tricks, driven by the same behaviour as the terminal face.

- Start typing, double-click the face or press the speech-bubble button and
  it opens into a chat. Esc closes it again, or stops a reply that is taking
  too long.
- The moon button turns do-not-disturb on and off; the dash hides the window.
- The tray icon brings it back, opens the chat, switches do-not-disturb and
  quits.
- Settings (tray menu, or the gear next to the message box) cover what people
  change most: name and personality, which brain answers and its fallback,
  the model, the voice, the wake word's strictness, the hotkey and quiet
  hours. Saving takes effect at once; everything else stays in the
  configuration file.

Building it needs the WebKitGTK libraries (Debian/Ubuntu:
`libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev`).
Once [voice](#voice) is set up the window hears and speaks like the terminal
face: three more buttons appear for talking right now, switching the
microphone off and stopping, and the tray gains a microphone switch. Start it
with `--no-voice` to keep it silent.

## Voice

Everything runs on your machine: [rustpotter](https://github.com/GiviMAD/rustpotter)
for the wake word, [whisper.cpp](https://github.com/ggerganov/whisper.cpp) for
speech recognition, and for the bot's own voice either
[Kokoro](https://huggingface.co/hexgrad/Kokoro-82M) or
[Piper](https://github.com/rhasspy/piper).

### Which voice

| Voice | Sounds | Needs |
|---|---|---|
| Kokoro | Natural, the best you can run at home today | A local speech server and a reasonably fast processor or any GPU |
| Piper | Clear but plainly synthetic | Almost nothing; fine on old laptops and small boards |

The bot uses Kokoro whenever a speech server answers and Piper otherwise
(`voice.engine = "auto"`). Set `engine` to `"server"` or `"piper"` to pin one.

Kokoro runs in a speech server with an OpenAI-style `/v1/audio/speech`
endpoint. [Kokoro-FastAPI](https://github.com/remsky/Kokoro-FastAPI) is one:

```sh
docker run -p 8880:8880 ghcr.io/remsky/kokoro-fastapi-cpu:latest   # or the -gpu image
```

That is all; the defaults under `[voice.server]` match it. Pick another voice
with `voice = "am_michael"` (the server lists them at `/v1/audio/voices`), and
point `url`, `model` and `sample_rate` elsewhere to use any other server that
speaks the same protocol. If replies come out slowly on your machine, switch
to Piper.

### Setting up

1. Get a Whisper model. For Piper also get a voice and install the `piper`
   program (skip those two downloads when you use Kokoro):
   ```sh
   mkdir -p ~/.config/alwaysbot/models && cd ~/.config/alwaysbot/models
   curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin
   curl -L -o voice.onnx https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx
   curl -L -o voice.onnx.json https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx.json
   ```
2. Teach the bot its wake word. It records you saying "hey <name>" a few
   times, so the wake word is your bot's own name in your own voice:
   ```sh
   alwaysbot wake train
   ```
3. Talk:
   ```sh
   alwaysbot listen
   ```

Say the wake phrase, wait for the chime and speak. After each reply the bot
keeps listening for a few seconds so you can go on without the wake phrase.
Pressing Enter starts listening without the wake phrase. `alwaysbot devices` lists microphones and
speakers; pick one with `voice.input_device` / `voice.output_device`.

### Interrupting

You never have to wait for the bot to finish. Any of these cuts it off, also
while it is still thinking, and it listens to you instead:

- say the wake phrase,
- press Ctrl+L in the terminal face, or the microphone button on the desktop
  face,
- press the hotkey, Ctrl+Alt+Space, from any window while the desktop face
  runs (`voice.hotkey`; empty turns it off; some Wayland desktops do not allow
  global hotkeys).

Esc, or the stop button, just makes it quiet without listening. Interrupting
by simply talking over it, with no wake phrase, is not there yet: the bot
would hear itself through the speakers.

Tuning lives under `[voice]` in the configuration: raise `wake_threshold` if
the bot wakes by accident, lower `speech_level` if it does not hear you, and
set `language` plus a multilingual Whisper model for other languages.

## Personality

Pick a ready-made persona when you set the bot up, or describe one yourself:

```sh
alwaysbot init --name Pixel --persona grumpy
alwaysbot init --personality "You are a retired lighthouse keeper who loves bad puns."
```

Personas: `cheerful`, `dry`, `calm`, `nerdy`, `grumpy`, `pirate`.

The bot shows a mood with every reply and can do small tricks (spin, wiggle,
wink, dance, bounce). It remembers the day you set it up as its birthday. It
also has a few easter eggs it answers on its own; try asking it to do a barrel
roll, or say its name three times. Finding the rest is up to you. Turn them
off with `easter_eggs = false` under `[bot]`.

## Permissions

What the bot may do is a Cedar policy in the Symbiont project, not code.

```sh
alwaysbot symbiont permissions open     # every installed tool (first-version default)
alwaysbot symbiont permissions locked   # talk only
```

The presets overwrite `policies/alwaysbot.cedar`. Put your own rules in another
`.cedar` file next to it; a `forbid` always wins. The starter tools read, list
and search files in folders you share through `[sandbox.roots]` in
`symbiont.toml`. Every tool call lands in Symbiont's audit journal.

## Do not disturb

```sh
alwaysbot dnd on --minutes 60
alwaysbot dnd off
alwaysbot dnd status
```

Quiet hours go in the configuration file:

```toml
[[dnd.quiet_hours]]
start = "22:00"
end = "07:00"
```

While do-not-disturb is on the bot ignores its wake word and does not speak.
Asking it something by hand still works.

## Memory

The bot keeps the conversation, facts you tell it and short summaries of past
sessions in a local SQLite file. Nothing leaves your machine except what the
brain you chose sends to its model.

```sh
alwaysbot memory show
alwaysbot memory forget 3
alwaysbot memory wipe --yes
```

You can also just say it: "remember that I take my coffee black", or "forget
what I said about coffee".

### Your notes as memory (Obsidian and friends)

Connect any folder of Markdown files: an Obsidian vault, a Logseq graph, a
file-based wiki, or plain notes.

```sh
alwaysbot notes add ~/Notes            # the bot may look things up there
alwaysbot notes add ~/Notes --write    # ...and keep its own memory there too
alwaysbot notes search sourdough starter
alwaysbot notes list
```

Before each reply the bot searches the connected folders for notes that match
what you said and gives the brain up to three short excerpts. It reads `.md`,
`.markdown` and `.txt` files and skips hidden folders such as `.obsidian`.

With `--write`, the bot mirrors what it remembers into an `AlwaysBot` folder
inside the vault: facts in `AlwaysBot/Memory.md` and one journal file per day
in `AlwaysBot/Journal/`. They are ordinary notes you can read and link to.
The bot never changes any other file in the vault. It does not read edits you
make in that folder back into its memory yet; use `alwaysbot memory` or just
tell it.

The search is by keywords, not meaning, and note text reaches whichever brain
you use, so connect only folders you are happy to share with that model.

## Configuration

Everything lives in one folder: `~/.config/alwaysbot`, or `$ALWAYSBOT_HOME`.

```toml
[bot]
name = "Pixel"
personality = "You are curious, warm and a little playful."

[brain]
kind = "symbiont"
fallback = "direct"     # optional: used when the main brain cannot be reached

[brain.direct]
base_url = "http://127.0.0.1:11434/v1"
model = "gemma4:12b"
api_key_env = ""        # name of the environment variable holding an API key
```

A fallback is only used when the main brain cannot be reached at all. A request
that Symbiont refused is never retried on another brain.

## Roadmap

- Packages to install the desktop face from.
- Interrupting by just talking over the bot, with echo cancellation so it
  does not hear itself.
- Voice polish: echo handling, a download helper for models, in-process
  speech output.
- Coding agents run as Symbiont managed agents, inside the sandbox.
- More tools for local services, and an "ask first" permissions preset.
- macOS and Windows.

## Development

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

| Crate | Purpose |
|---|---|
| `alwaysbot-core` | Configuration, state machine, do-not-disturb, memory, reply parsing, personas, easter eggs |
| `alwaysbot-audio` | Speech detection, the voice loop core, wake word, speech recognition, speech output |
| `alwaysbot-brain` | The `Brain` trait, its backends and the shared turn logic |
| `alwaysbot` (`crates/alwaysbot-cli`) | The command line and the terminal face |
| `alwaysbot-desktop` | The face as a desktop window (Tauri), with its plain HTML/CSS/JS in `ui/` |
| `symbiont/` | The agent, tools and policy presets installed into the Symbiont project |

## Credits

Inspired by [desktop-ai-buddy](https://github.com/gtradigo/desktop-ai-buddy).

## License

Apache-2.0
