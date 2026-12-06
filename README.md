# AlwaysBot

A local, always-on desktop AI buddy that you name yourself. It remembers you
across sessions, can stay quiet when you ask, and runs inside
[Symbiont](https://symbiont.dev) so you decide what it may touch on your
machine.

<p align="center">
  <img src="docs/images/hero.png" width="900" alt="AlwaysBot's face window in the dark and light looks, with a happy face and its last answer underneath, and the bot as a desktop pet: the robot and Ferris the crab, each with a speech bubble">
</p>

> **Status: early.** The brains, memory, do-not-disturb, personality and text
> chat work today, and the bot has a face in the terminal and in a small
> desktop window, which can also leave it and roam your screen as a
> [desktop pet](#pet-mode-experimental). Voice (wake word,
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

## Install

Each [release](https://github.com/jaschadub/AlwaysBot/releases) has
ready-built packages for 64-bit x86 Linux, so you do not need Rust:

| File | For |
|---|---|
| `AlwaysBot_<version>_amd64.deb` | Debian, Ubuntu and their relatives. The desktop face and the `alwaysbot` command line program. |
| `AlwaysBot-<version>-1.x86_64.rpm` | Fedora, openSUSE and their relatives. The same two programs. |
| `AlwaysBot_<version>_amd64.AppImage` | Any distribution, without installing: the desktop face only. |
| `alwaysbot-<version>-linux-x86_64.tar.gz` | Both programs as plain files, for your own `PATH`. Needs the libraries listed under [On the desktop](#on-the-desktop) (the runtime ones, without `-dev`). |

On Ubuntu:

```sh
sudo apt install ./AlwaysBot_0.3.0-alpha_amd64.deb
alwaysbot init
alwaysbot-desktop
```

The package is called `always-bot` (`sudo apt remove always-bot` takes it
away again). It pulls in what the window and sound need, and recommends
`libgtk-layer-shell0` for [pet mode](#pet-mode-experimental) on Wayland.
The desktop face is in your app launcher as AlwaysBot. Voice still needs
its models, see [Voice](#voice).

The speech recognition built into the packages needs a processor with AVX2
(Intel since 2013, AMD since 2015). On an older one, build from source.

The packages are built by the release workflow in this repository and are
not on a package server yet, so updates come from the releases page.

### Checking a download

Every file comes with a `.sigstore.json` file: a [cosign](https://docs.sigstore.dev/cosign/system_config/installation/)
signature made by this repository's release workflow, with no long-lived
key, and recorded in the public Sigstore transparency log. To check a file
before installing it, with the version you downloaded:

```sh
cosign verify-blob AlwaysBot_0.3.0-alpha_amd64.deb \
  --bundle AlwaysBot_0.3.0-alpha_amd64.deb.sigstore.json \
  --certificate-identity "https://github.com/jaschadub/AlwaysBot/.github/workflows/release.yml@refs/tags/v0.3.0-alpha" \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

`Verified OK` means the file was built by that workflow from that tag and
has not changed since. `SHA256SUMS` is signed the same way; once it is
checked, `sha256sum -c --ignore-missing SHA256SUMS` checks the rest.

## Quick start

To build from source instead of [installing a package](#install), you need
Rust 1.91 or newer for the command line program and the terminal face; the [desktop face](#on-the-desktop) needs Rust 1.92. Linux is the
supported platform for now. The build needs ALSA headers, CMake and Clang:

```sh
sudo apt install libasound2-dev cmake clang     # Debian/Ubuntu names
cargo install --locked --path crates/alwaysbot-cli

alwaysbot init                 # name your bot, pick a brain
alwaysbot doctor               # see what is missing
alwaysbot chat                 # talk to it in the terminal
alwaysbot face                 # or give it a face
```

`init` asks for the bot's name. Without an answer (or without a terminal) the
bot is called Buddy and wakes to "hey buddy"; `--name` picks another, and the
examples below call theirs Pixel.

`doctor` ends with one of three verdicts: everything is in place, text chat
is ready but voice is not (the lines marked `missing` say what to get), or
there are problems that stop the bot from answering at all.

### With a local model, no Symbiont

```sh
ollama pull gemma4:12b
alwaysbot init --name Pixel --brain direct
alwaysbot chat
```

The default local model is `gemma4:12b` (about 8 GB to download, supports
tools). `alwaysbot doctor` tells you when the configured model has not been
pulled yet. Change it under `[brain.direct]` in the configuration:

| Your machine | Model |
|---|---|
| No GPU, or under 8 GB of memory to spare | `gemma4:e2b` |
| 8 GB GPU or a 16 GB laptop | `gemma4:e4b` |
| 12 GB GPU or more (default) | `gemma4:12b` |
| 24 GB GPU | `gemma4:26b` or `qwen3.8:27b` |

Ollama unloads a model after five idle minutes, so the first reply after a
break can take a minute while it loads again. To keep it in memory, set
`OLLAMA_KEEP_ALIVE=-1` for the Ollama server (or a duration such as `2h`).
With the systemd service: `sudo systemctl edit ollama`, add
`Environment="OLLAMA_KEEP_ALIVE=-1"` under `[Service]`, then
`sudo systemctl restart ollama`.

### Inside Symbiont

Requires [`symbi`](https://github.com/ThirdKeyAI/symbiont) 3.0 and its Linux
Landlock prerequisites (`symbi doctor` checks them).

```sh
alwaysbot init --name Pixel --brain symbiont
alwaysbot symbiont init        # creates the project with the bot's agent, tools and policy

cd "$(alwaysbot symbiont path)"
export ALWAYSBOT_SYMBIONT_TOKEN="$(openssl rand -hex 24)"
export ALWAYSBOT_SYMBIONT_API_TOKEN="$(openssl rand -hex 24)"
SYMBIONT_API_TOKEN="$ALWAYSBOT_SYMBIONT_API_TOKEN" symbi up --http.token "$ALWAYSBOT_SYMBIONT_TOKEN"
```

The first token lets AlwaysBot talk to the bot's agent; the second lets it
answer tool calls that wait for your approval (see
[Permissions](#permissions)). Then, in another terminal with both variables
set the same way:

```sh
alwaysbot chat
```

Symbiont picks its model from its usual environment variables. For a local
Ollama: `OPENAI_API_KEY=ollama`, `OPENAI_BASE_URL=http://localhost:11434/v1`,
`CHAT_MODEL=gemma4:12b`.

### With a coding agent

Claude Code, Codex and Cursor answer through their own command lines
(`claude`, `codex`, `cursor-agent`), signed in as you. Each request starts the
agent once, so a quick model matters more than a clever one:

```sh
alwaysbot init --name Pixel --brain claude-code
alwaysbot brain model sonnet                      # Claude Code: haiku (default), sonnet or opus
alwaysbot brain model --brain codex gpt-6.1-terra # any model name the agent knows
alwaysbot brain model --brain codex --agent-default
```

The model goes to the agent as `--model <name>`. Claude Code defaults to
`haiku`, its fastest model; its aliases `haiku`, `sonnet` and `opus` always
mean the newest of each. Codex and Cursor use their own default unless you
pick one. The settings window has the same choice under "Brain", with
"Another model…" for names it does not list. `alwaysbot doctor` shows the
model in use.

Claude Code gets AlwaysBot's instructions in place of its own
(`--system-prompt`), so it answers as your bot rather than as a coding
assistant. Chat commands such as `/clear` are handled by AlwaysBot and never
reach the agent.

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
  the model, the voice, microphone and speakers (picked from lists with
  readable names), the wake word's strictness, talking over the bot and
  echo cancelling, the hotkey and quiet hours. Saving takes effect at once; everything else stays in the
  configuration file.

<p align="center">
  <img src="docs/images/chat.png" width="560" alt="The face window opened into a chat, in the dark and the light look: questions about the weather and a fact to remember, with the bot's answers">
</p>

Every mood, drawn by the same behaviour as the terminal face:

<p align="center">
  <img src="docs/images/face-moods.png" width="840" alt="The face window in each mood: neutral, happy, excited, listening, thinking, surprised, confused, sad, angry, sleepy, asleep with do-not-disturb on, and neutral in the light look">
</p>

<p align="center">
  <img src="docs/images/settings.png" width="700" alt="The settings window: name, personality, location and easter eggs; which brain answers and its fallback, the model, the tools preset and the voice">
</p>

Building it needs Rust 1.92 or newer and the WebKitGTK libraries (Debian/Ubuntu:
`libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev`).
Once [voice](#voice) is set up the window hears and speaks like the terminal
face: three more buttons appear for talking right now, switching the
microphone off and stopping, and the tray gains a microphone switch. Start it
with `--no-voice` to keep it silent.

The face, its chat and the settings are light or dark as your desktop is
set, and follow a change at once. The choice is read from the GNOME interface
settings (`color-scheme`, else a GTK theme with "dark" in its name), which
Ubuntu's Appearance settings write; elsewhere set it with `gsettings set
org.gnome.desktop.interface color-scheme prefer-light` (or `prefer-dark`).
With nothing chosen it stays dark.

Only the head, its caption and the speech bubble take clicks; the see-through
area around them lets clicks through to the window underneath.

A face that is running can be reached from outside, for key binds and
scripts: `alwaysbot-desktop --talk`, `--toggle-mute`, `--toggle-dnd`,
`--show`, `--chat` and `--toggle-pet`. Starting it a second time shows the one that runs.

### Wayland

Wayland gives the desktop, not the app, the say over two things the face
would like to do itself. The face tells you so in its chat and its settings
instead of failing quietly, and here is what to do about each.

**Staying on top.** The window asks to float (it has a fixed size, which
tiling desktops take as the cue), but whether it stays above other windows,
on every workspace, without blur or a border, is for the desktop to decide.
On Hyprland 0.53 or newer, with your bot's name in place of Buddy:

```ini
windowrule = float on, pin on, no_blur on, no_shadow on, border_size 0, match:class ^(alwaysbot-desktop)$, match:title ^(Buddy)$
```

On Hyprland up to 0.52:

```ini
windowrulev2 = float, class:^(alwaysbot-desktop)$, title:^(Buddy)$
windowrulev2 = pin, class:^(alwaysbot-desktop)$, title:^(Buddy)$
windowrulev2 = noblur, class:^(alwaysbot-desktop)$, title:^(Buddy)$
windowrulev2 = noshadow, class:^(alwaysbot-desktop)$, title:^(Buddy)$
windowrulev2 = noborder, class:^(alwaysbot-desktop)$, title:^(Buddy)$
```

The title keeps the rules off the settings window. `hyprctl clients` shows
the class and title your system reports, should they differ. On GNOME the
window menu (Alt+Space) has "Always on Top"; KDE has window rules under
System Settings; Sway has `for_window [app_id="alwaysbot-desktop"] floating enable, sticky enable`.

**The hotkey.** Wayland does not let an app register a global hotkey, so
`voice.hotkey` is not active there. Bind a key in the desktop instead. On
Hyprland:

```ini
bind = CTRL ALT, space, exec, alwaysbot-desktop --talk
```

**Messages at startup.** `Gtk-WARNING: gtk_window_set_titlebar() called on a
realized window` and `libayatana-appindicator is deprecated` come from the
window and tray libraries, on every start, and mean nothing is wrong. Audio
libraries no longer print their own device probing; set
`ALWAYSBOT_AUDIO_DEBUG=1` to see it when you are chasing a sound problem.

### Pet mode (experimental)

The face can also leave its window and roam the screen with a small body,
like the desktop pets of old: it walks along the bottom of the screen and
the tops of windows, steps off their ends and falls, climbs the sides of the
screen and of windows, rides along when you move the window it stands on,
sits, naps when the bot nods off, and keeps out of sight while something is
full screen. Click it to talk (it stops and turns to you, and its answers
show in a bubble above it); drag it to carry it somewhere else. Voice works
as with the window.

<p align="center">
  <img src="docs/images/pet-dance.gif" width="480" alt="The robot and Ferris the crab doing their dance with music notes">
</p>

Switch it on and off from the tray ("Pet mode on/off"), with
`alwaysbot-desktop --toggle-pet`, or with the window button in the pet's
chat. The choice is remembered in `desktop-mode` in AlwaysBot's folder.

It keeps the face it has in the window, so its moods show while it roams:
surprised while it falls, excited while you hold it, happy when it lands a
trick. Ask it to dance and it does an eight-second routine with music notes;
spin, bounce, wiggle and wink work with the whole body too. The chat opens
above the pet, or below it when the pet is near the top of the screen, and
stays open until you close it or click the pet again. The pet follows the
desktop's light or dark setting like the window does.

How active it is is up to you: the "How active" slider in the settings
window's Pet section (or `pet_activity = 1` to `5` under `[bot]` in the
configuration) goes from calm, which mostly sits and naps, to lively, which
roams, climbs and now and then shows off a trick on its own. The middle is
the default. A calmer pet also costs less CPU, since a pet that sits still
needs no drawing.

#### Characters

The pet is the robot by default; choose another look in the settings window
("Pet", with a moving preview) or with `alwaysbot character use ferris`.
AlwaysBot ships with the robot and Ferris, the Rust crab, who walks sideways
and snips its claws. `alwaysbot character list` shows them all.

<p align="center">
  <img src="docs/images/pet-poses.png" width="900" alt="The robot in the dark look and Ferris in the light look, each standing, walking, falling, climbing, sitting, sleeping, being held and performing">
</p>

<p align="center">
  <img src="docs/images/character-picker.png" width="360" alt="The Pet section of the settings window with Ferris chosen and a moving preview of it">
</p>

Make your own: a character pack is a folder with a `character.toml` and a few
pictures, one per moving part (body, arms or claws, legs). AlwaysBot moves
the parts and draws the bot's face onto the body, so every mood and trick
works. Put it in the folder `alwaysbot character folder` prints;
`alwaysbot character check <folder>` checks it and
`alwaysbot character preview <folder>` writes a page that shows it moving.
[characters/SKILL.md](characters/SKILL.md) is the step-by-step guide (a
coding agent can follow it to make a pack from a picture), and
[characters/README.md](characters/README.md) says how to send one in. Packs
are pictures and settings only; nothing in one is ever run.

To try it on Ubuntu with Hyprland:

```sh
sudo apt install libgtk-layer-shell0
cargo run --release -p alwaysbot-desktop
./target/release/alwaysbot-desktop --toggle-pet    # from another terminal, or use the tray menu
```

With `alwaysbot-desktop` on your `PATH`, a key bind in `hyprland.conf` sends
it out and calls it back:

```ini
bind = SUPER, P, exec, alwaysbot-desktop --toggle-pet
```

Where windows are comes from Hyprland, Sway or X11; anywhere else the pet
keeps to the floor and the screen's sides. On Wayland it needs the
layer-shell protocol (Hyprland, Sway, KDE Plasma; not GNOME) and the
`gtk-layer-shell` library (Debian/Ubuntu `libgtk-layer-shell0`, Arch
`gtk-layer-shell`); without them the face stays in its window and says why.
On Hyprland the pet is a layer surface with the namespace `alwaysbot-pet`,
so `layerrule`s can match it; window rules do not. On X11 it needs a
compositor for the see-through parts.

Without a graphics card doing the drawing the roaming pet costs about a third
of a CPU core, against about a fifth for the face in its window, so switch it
back when you need the power. Pet mode is new: it has been tried on Sway and
X11 but not yet on Hyprland itself, and some behaviour may still change.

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
docker run -d --restart unless-stopped --name kokoro \
  -p 127.0.0.1:8880:8880 ghcr.io/remsky/kokoro-fastapi-cpu:latest   # or the -gpu image
```

`127.0.0.1:` keeps the server reachable from this computer only (without it,
Docker opens the port to your whole network), `-d` runs it in the background
and the restart policy brings it back after a reboot.

That is all; the defaults under `[voice.server]` match it. Pick another voice
in the desktop face's settings, or with `voice = "am_michael"` (the server
lists them at `/v1/audio/voices`), and
point `url`, `model` and `sample_rate` elsewhere to use any other server that
speaks the same protocol. If replies come out slowly on your machine, switch
to Piper.

### Setting up

1. Get a Whisper model. For Piper also install the `piper` program and get
   a voice (skip both when you only use Kokoro, but then the bot is silent
   whenever the speech server is not running):
   ```sh
   pipx install piper-tts         # or: pip install piper-tts; Arch has piper-tts in the AUR
   piper --help                   # the program must be on your PATH under this name
   ```
   If yours has another name or place, set `voice.piper` to it. Then the
   models:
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
Pressing Enter starts listening without the wake phrase.

The bot uses the system's default microphone and speakers. With PipeWire or
PulseAudio, which is nearly every desktop, the sound server shares the
devices between programs and decides which one is used: choose the
microphone and speakers in your desktop's sound settings (`pavucontrol`, or
`wpctl status` and `wpctl set-default <id>`) and leave `input_device` and
`output_device` unset. A sound card named directly is usually busy there.
Should a named device not be available, the bot says so and uses the default
instead of going silent.

Without a sound server, `alwaysbot devices` lists the sound cards under
readable names and shows the line to put under `[voice]`, such as
`input_device = "USB Webcam"`; the desktop face's settings have the same
list. `alwaysbot devices --all` prints every name ALSA offers.

### Interrupting

You never have to wait for the bot to finish. Any of these cuts it off, also
while it is still thinking, and it listens to you instead:

- just start talking while it speaks (`voice.talk_over`, on by default). It
  stops and records what you say from your first word, no wake phrase
  needed,
- say the wake phrase,
- press Ctrl+L in the terminal face, or the microphone button on the desktop
  face,
- press the hotkey, Ctrl+Alt+Space, from any window while the desktop face
  runs (`voice.hotkey`; empty turns it off). This works on X11 only,
- run `alwaysbot-desktop --talk`, which tells the running face to listen.
  Bind a key to it in your desktop's shortcut settings and you have a talk
  key that works everywhere, [Wayland](#wayland) included.

Esc, or the stop button, just makes it quiet without listening.

Talking over the bot works on speakers because AlwaysBot cancels its own
echo: it knows what it plays and takes that sound out of what the microphone
hears, with the echo canceller from WebRTC (AEC3) built in, so nothing needs
setting up. The wake word hears through it too. With a headset, or when your
desktop already cancels echo, turn `voice.echo_cancel` off (also in the
settings).

`alwaysbot echo-test` measures how well it works in your room: the bot
talks twice, once while you stay quiet and once while you talk over it, and
the test prints how loud its echo is before and after cancelling, how loud
your voice is, whether the bot would stop, and a `voice.talk_over_level` to
use if the current one does not fit (0.02 by default; the bar also rises by
itself with echo that is left over). If the bot stops by itself, raise it; if
it ignores you, lower it. To watch it live, start the face from a terminal
with `ALWAYSBOT_VOICE_DEBUG=1`: twice a second while the bot talks it prints
the loudest sound heard, the echo left, the level needed and how long you
have been talking. `alwaysbot doctor` says whether talking over is on.

PipeWire can also cancel echo for the whole desktop, which helps calls in
other programs too. Load its module and make its devices the default:

```sh
pactl load-module module-echo-cancel aec_method=webrtc \
  source_name=echo_cancel_source sink_name=echo_cancel_sink
pactl set-default-source echo_cancel_source
pactl set-default-sink echo_cancel_sink
```

Then set `echo_cancel = false` under `[voice]` so the echo is not cancelled
twice. `pactl unload-module module-echo-cancel` undoes it; a file in
`~/.config/pipewire/pipewire.conf.d/` makes it stay (see PipeWire's
`module-echo-cancel` documentation).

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
Pick a preset with a command or under "Tools" in the desktop settings:

```sh
alwaysbot symbiont permissions open     # tools that only read run; tools that change something ask first (default)
alwaysbot symbiont permissions ask      # every tool asks first
alwaysbot symbiont permissions locked   # talk only
alwaysbot symbiont permissions          # which one is on
```

Restart `symbi up` after switching. The presets overwrite
`policies/alwaysbot.cedar`. Put your own rules in another `.cedar` file next
to it; a `forbid` always wins. The starter tools read, list and search files
in folders you share through `[sandbox.roots]` in `symbiont.toml`. Every tool
call lands in Symbiont's audit journal.

**Asking first.** A tool that changes something (any web call but `GET`)
always asks, whatever the preset. Under `ask` every tool does. Symbiont
itself holds such a call until you answer, so the bot cannot skip the
question: the tool's manifest carries `human_approval = true`, and the `ask`
policy refuses any tool call that arrives without an approval, even one
whose manifest was added by hand without the flag.

The question shows in the desktop face's chat with **Allow** and **Deny**
buttons, along with what the model wants to send:

> Pixel wants to use set_light (room: kitchen). Allow it?

<p align="center">
  <img src="docs/images/ask-first.png" width="560" alt="The chat in the dark and light look with a question from the bot, wanting to use set_light for the kitchen, and Allow and Deny buttons">
</p>

Answer with a button, by typing yes or no, or out loud: with a voice the bot
says "May I use set light? Say yes or no." and listens once it has said it.
It speaks only the tool's name, never what the model filled in, so a reply
cannot make the bot say "yes" to itself. Anything that sounds like no is a
no, an unclear answer is not taken, and no answer within a minute
(`ask_seconds` under `[brain.symbiont]`) counts as no. Under `locked` held
calls are turned down without asking.

From a terminal, `alwaysbot approvals` lists what waits, and
`alwaysbot approvals allow <id>` or `deny <id>` answers. The terminal face and
`alwaysbot chat` do not ask yet; answer from a second terminal or use the
desktop face.

AlwaysBot answers through Symbiont's runtime API (`/api/v1/approvals` on
port 8080), which needs the token `symbi up` was started with in
`SYMBIONT_API_TOKEN`; AlwaysBot reads it from `ALWAYSBOT_SYMBIONT_API_TOKEN`
(`api_token_env`). Without it nothing can be approved and such calls are
refused once Symbiont's own wait (two minutes) runs out. That token can
approve anything held, so keep it like a password. A tool may never point
at the runtime itself; `tools add-api` refuses its addresses.

## Time, weather and web APIs

**Time and date.** Every request tells the bot the day, the date, the time
and your time zone from your computer's clock. That works with every brain
and needs no tool. Set `location = "Lisbon, Portugal"` under `[bot]` (or
"Where you are" in the desktop settings) and it also knows where you are, so
"what's the weather?" needs no place. The location is sent to whichever
model answers; leave it empty if you would rather not.

**Tools** are how the bot reaches anything beyond the conversation. They
exist only for the Symbiont brain, because Symbiont is what keeps them in
bounds. `alwaysbot tools list` shows each tool and exactly what it reaches:

| Tool | Reaches |
|---|---|
| `find_place` | `GET https://geocoding-api.open-meteo.com/v1/search` |
| `weather` | `GET https://api.open-meteo.com/v1/forecast` |
| `list_files`, `read_file`, `grep_files` | The folders you shared, read only |

Weather comes from [Open-Meteo](https://open-meteo.com), which needs no
account or key. The place name or coordinates you ask about are sent there.

**Your own API** becomes a tool with one command and no rebuild:

```sh
alwaysbot tools add-api stock_quote \
  --url "https://api.example.com/v1/quote/{symbol}?currency={currency}" \
  --description "Latest price of a stock by its ticker symbol." \
  --key-env STOCK_API_KEY
```

Restart `symbi up` (with `STOCK_API_KEY` set in its environment) and the bot
can use it. `alwaysbot tools remove stock_quote` takes it away again.

**A tool that changes something** takes `--method` and, for a body, JSON with
the arguments inside its strings. It asks you before every call:

```sh
alwaysbot tools add-api light_on --local --method POST \
  --url "http://192.168.1.20:8123/api/services/light/turn_on" \
  --body '{"entity_id": "light.{room}"}' \
  --description "Switch on the light in one room." \
  --key-env HOME_ASSISTANT_TOKEN
```

How this is kept tight:

- Each web tool is bound to **one address**: one host, one path, a `GET`
  request and the query keys in the address you gave. The host is fixed
  text; the model cannot choose where a request goes. There is no "fetch any
  URL" tool.
- **Keys never reach the model.** You name the environment variable; Symbiont
  reads it and adds the header itself. The key is not in the tool's
  description, the prompt, the configuration or the logs, and a response that
  echoes it back is withheld.
- **Your own network is off limits** unless you say so. Addresses on this
  computer or the home network (localhost, 192.168.x.x, 10.x.x.x, cloud
  metadata addresses) are refused. `--local` allows exactly one such address
  and port, given by its number, for something like Home Assistant:
  `--url "http://192.168.1.20:8123/api/states/{entity}" --local`.
- Addresses must be `https://` (plain `http://` only with `--local`).
  Redirects are not followed, and each tool has small limits on how often it
  may be called and how much it may send and receive.
- What the model fills in is checked before anything is sent: an argument
  is one word of letters, digits and `._~-` unless you mark it as free text
  with `--text`, and free text can only go in the query or the body. In a
  body, arguments must sit inside JSON strings, where Symbiont escapes them.
- Tools read (`GET`) unless you give `--method`. Any other method means the
  tool **asks you first**, every time, in every preset.
- On top of all this the [permissions](#permissions) decide whether a tool
  may run at all: `locked` turns every tool off, and a `forbid` line turns
  off one.

A Symbiont project made before these tools existed gets them by running
`alwaysbot symbiont init` again; it adds what is missing and keeps your
edits.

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

In any chat (the desktop face, the pet, `alwaysbot face` and `alwaysbot
chat`), type `/clear` to start the conversation fresh: the bot deletes the
conversation so far and will not see it again, while the facts it remembers
and the summaries of earlier sessions stay. Afterwards it knows that it was
cleared, so "was it cleared?" gets a true answer. `/help` lists the commands.
These are handled by AlwaysBot itself and never sent to the brain.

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
what you said and gives the brain up to three short excerpts. The brain is
also told every time that it can read your notes, how many there are and the
titles of the five most recently changed ones, so "can you see my notes?"
gets a truthful answer even when no note matches. It reads `.md`,
`.markdown` and `.txt` files and skips hidden folders such as `.obsidian`.

A face, pet or chat that is already running picks up a newly connected folder
with your next message. `alwaysbot notes list` and `alwaysbot doctor` say
whether each folder can be read and how many notes it holds.

With the Symbiont brain, `notes add` (and `symbiont init`) also lets
Symbiont's read-only file tools (`list_files`, `grep_files`, `read_file`)
see the folders, under `/workspace/notes/<folder name>`, through
`[sandbox.roots] source_roots` in `symbiont.toml`. Entries you add there
yourself are kept. Restart `symbi up` after connecting or removing a folder.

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

[brain.claude_code]
model = "haiku"         # "" leaves it to the agent; a command may place it with {model}
```

A fallback is only used when the main brain cannot be reached at all. A request
that Symbiont refused is never retried on another brain.

## Roadmap

- Packages in a package repository, so updates come by themselves.
- Pet mode: more tricks and moves, and checked on more desktops. The
  chosen character in the face's window too, not only when roaming.
- Voice polish: a download helper for models, in-process
  speech output.
- Coding agents run as Symbiont managed agents, inside the sandbox.
- Asking first from the terminal face and `alwaysbot chat`, not only the
  desktop face.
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
