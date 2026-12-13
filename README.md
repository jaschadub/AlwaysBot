# AlwaysBot

**[alwaysbot.org](https://alwaysbot.org/)** · **[Documentation](https://docs.alwaysbot.org/)** · [Releases](https://github.com/jaschadub/AlwaysBot/releases)

**A desktop buddy you talk to, not type at.** Give it a name, say
"hey Pixel" and it looks up, listens and answers out loud. Interrupt it
mid-sentence and it stops and listens, right through your laptop speakers,
no headset or push-to-talk needed. Every part of it, from the wake word to
the voice to the brain, can run on your own machine, with nothing sent
anywhere.

<p align="center">
  <img src="docs/images/hero.png" width="960" alt="AlwaysBot's face window in the dark and light looks, with a happy face and its last answer underneath, and the bot as a desktop pet: the robot, Ferris the crab and the black kitten, each with a speech bubble">
</p>

## What it does

- **Voice first.** A wake word trained on your own voice saying your bot's
  name, speech recognition with whisper.cpp, and a natural voice from
  Kokoro, or Piper on modest hardware. After each answer it keeps listening
  for a moment, so a conversation flows without repeating its name.
- **Talk over it.** Start speaking while it talks and it stops and listens
  from your first word. Built-in echo canceling (WebRTC AEC3) takes its own
  voice out of what the microphone hears, so this works on speakers.
- **Local if you want it, all of it.** Wake word, speech recognition, echo
  canceling, memory and notes always run on your machine. Add Kokoro or
  Piper and a local model through Ollama and nothing leaves it. Cloud
  models, coding agents and web tools are there if you choose them, and
  off until you do. See [Running fully local](https://docs.alwaysbot.org/local/).
- **A face with moods**, in a small always-on-top window you can resize,
  or roaming your screen as a desktop pet that climbs windows, naps, dances
  to your music and pulls the odd stunt when you are away: the robot,
  Ferris the crab, a black kitten, a character from the
  [character store](https://characters.alwaysbot.org/), or
  [one you make](characters/SKILL.md).
- **Your choice of brain:** a local model, your own GPU server, an OpenAI,
  Anthropic or OpenRouter key, any OpenAI-compatible API, a personal agent
  (OpenClaw, Hermes Agent), or a coding agent you already use (Claude Code,
  Codex, Cursor), which looks things up on the web with the permissions you
  already gave it ([how](https://docs.alwaysbot.org/brains/#what-a-coding-agent-may-do)).
- **Everyday jobs:** reminders and timers, notes by voice, answers from
  your notes with a link to the note, web search, and a
  [morning brief](https://docs.alwaysbot.org/brief/) if you want one.
- **You decide what it may touch.** It runs inside
  [Symbiont](https://symbiont.dev): tools follow your Cedar policy, anything
  that changes something asks you first (by button or out loud), and every
  call is audited.
- **It remembers you**, in a local SQLite file, and can read your Obsidian
  or other notes folder. You can see and edit what it knows about you,
  read a log of what it did, and back it all up.
- **It knows when to be quiet**: do-not-disturb, quiet hours, and a
  personality of your choosing.

<p align="center">
  <img src="docs/images/forget.png" width="380" alt="The robot pet standing on top of a terminal window with its chat open. The user asks Buddy to stop saying &quot;you're the best human I've ever known&quot; every time, Buddy agrees to skip the line, and a note says it forgot that fact">
  &nbsp;
  <img src="docs/images/ferris-time.png" width="286" alt="Ferris the crab standing on the edge of a terminal window on a real desktop, with a speech bubble saying &quot;It is 9:50 AM right now.&quot;">
</p>
<p align="center"><sub>Real desktops: Buddy on a terminal window, being told to tone down the flattery (it forgets on request), and Ferris telling the time.</sub></p>

<p align="center">
  <img src="docs/images/desktop-pet.gif" width="960" alt="A desktop with a terminal and a browser showing the AlwaysBot GitHub page. Left alone, the robot pet rides a zip line and fires itself out of a cannon, then vanishes; Ferris the crab floats up on a balloon and drifts down under a parachute, then rides a zip line; Gopher swings on a rope">
</p>
<p align="center"><sub>Left alone on a real desktop, the robot, Ferris and Gopher (from the <a href="https://characters.alwaysbot.org/">character store</a>) pull their own stunts.</sub></p>

<p align="center">
  <img src="docs/images/pet-dance.gif" width="720" alt="The robot, Ferris the crab and the black kitten doing their dance with music notes">
</p>
<p align="center"><sub>The three characters that come with it, dancing. <a href="https://docs.alwaysbot.org/pet-mode/#characters">Pick one, or make your own</a>.</sub></p>

> **Status: beta (0.4.0-beta.3), for Linux and Mac (the Mac app is experimental).** Text chat, the brains,
> memory, do-not-disturb, the desktop face and pet mode work today. Voice
> and talking over the bot are newer and still being tried on more hardware,
> especially on Wayland, so expect rough edges and please report them.
> What 0.4.0-beta.3 brought is listed in the [roadmap](https://docs.alwaysbot.org/roadmap/#new-in-040-beta3).

## Quick start

The install script picks the right package for your system, checks its
checksum and signature, installs it, lists which optional parts (a local
model, a voice, pet mode on Wayland) you already have, offers to set up
the rest (no by default; the app's welcome window can do it too) and ends
with `alwaysbot doctor`. Read it
first, then run it:

```sh
curl -fsSLO https://alwaysbot.org/install.sh
less install.sh
bash install.sh             # --dry-run shows what it would do
```

See [the install script](https://docs.alwaysbot.org/install/#install-script)
for its options and the one-line form. Or install the package for your distribution yourself from the
[latest release](https://github.com/jaschadub/AlwaysBot/releases) (signed;
see [Install](https://docs.alwaysbot.org/install/) for .rpm, Arch Linux, AppImage, checking signatures and
building from source). On Ubuntu, with a local model from
[Ollama](https://ollama.com):

```sh
sudo apt install ./AlwaysBot_0.4.0-beta.3_amd64.deb
```

Open AlwaysBot from your app launcher. On the first start it looks for
models on your computer, offers to download one if there are none, says
hello with the one you pick and opens the chat
([First start](https://docs.alwaysbot.org/install/#first-start)).

Then give it a voice, all of it local. In the app, Settings under Voice
downloads speech recognition and a voice and teaches it its name; the Piper
program that speaks is installed once in a terminal (`pipx install
piper-tts`, as Settings says). By hand:

```sh
# its voice: a Kokoro speech server on this computer only (needs Docker;
# the image is a few GB. Piper works without Docker, see docs/voice.md)
docker run -d --restart unless-stopped --name kokoro \
  -p 127.0.0.1:8880:8880 ghcr.io/remsky/kokoro-fastapi-cpu:latest

# its ears: a Whisper model for speech recognition (about 150 MB)
# on a Mac the folder is ~/Library/Application Support/alwaysbot/models
mkdir -p ~/.config/alwaysbot/models && cd ~/.config/alwaysbot/models
curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin

alwaysbot mic-test      # see the mic level and what the bot heard
alwaysbot wake train    # say "hey" and your bot's name a few times
alwaysbot doctor        # checks everything and says what is missing
```

Restart AlwaysBot, say "hey" and its name, and talk. Cut in whenever you
like. Each part works on its own: the Whisper model alone already gives you
push-to-talk with written answers ([Voice](https://docs.alwaysbot.org/voice/#setting-up)).

## Documentation

The full documentation is at **[docs.alwaysbot.org](https://docs.alwaysbot.org/)**,
with search (the same pages are in `docs/` in this repository):

| | |
|---|---|
| [Install](https://docs.alwaysbot.org/install/) | Install script, packages, signature checks, building from source |
| [Running fully local](https://docs.alwaysbot.org/local/) | What runs where; a setup where nothing leaves your machine |
| [Voice](https://docs.alwaysbot.org/voice/) | Wake word, Kokoro and Piper, talking over the bot, echo canceling, microphones |
| [Brains and models](https://docs.alwaysbot.org/brains/) | Ollama, your own server, cloud APIs, personal agents, Symbiont, Claude Code, Codex and Cursor |
| [The face](https://docs.alwaysbot.org/desktop/) | Desktop window, chat, settings, light and dark, terminal face |
| [Pet mode](https://docs.alwaysbot.org/pet-mode/) | The roaming pet and its characters: robot, Ferris, kitten, your own |
| [Wayland and Hyprland](https://docs.alwaysbot.org/wayland/) | Window rules and key binds |
| [macOS](docs/macos.md) | Mac support in progress: what works, trying the test build |
| [Windows](docs/windows.md) | Windows support in progress, not released yet |
| [Permissions](https://docs.alwaysbot.org/permissions/) | Open, ask and locked presets, approvals |
| [Time, weather and web APIs](https://docs.alwaysbot.org/tools/) | Tools, web search, MCP servers on this computer, adding your own API safely |
| [Security](https://docs.alwaysbot.org/security/) | What stays local, how tools are gated, reporting a vulnerability |
| [Memory and notes](https://docs.alwaysbot.org/memory/) | What it remembers, "What I know about you", `/clear`, Obsidian vaults |
| [Backup and restore](https://docs.alwaysbot.org/backup/) | Saving everything the bot keeps, and bringing it back |
| [Activity log](https://docs.alwaysbot.org/activity/) | What the bot did and when |
| [Clipboard, screen and notifications](https://docs.alwaysbot.org/context/) | Help with what you copied or see, noticing notifications |
| [Morning brief](https://docs.alwaysbot.org/brief/) | One short line about your day, once a morning |
| [Personality and do-not-disturb](https://docs.alwaysbot.org/personality/) | Personas, moods, easter eggs, quiet hours |
| [Configuration](https://docs.alwaysbot.org/configuration/) | The configuration file |
| [Troubleshooting](https://docs.alwaysbot.org/troubleshooting/) | When it is silent, slow or deaf |
| [Development](https://docs.alwaysbot.org/development/) | Building, checks and crates |
| [Contributing](https://docs.alwaysbot.org/contributing/) | Bug reports, pull requests, characters |
| [Roadmap](https://docs.alwaysbot.org/roadmap/) | What is new in 0.4.0-beta.3, and what is planned |

## How it fits together

```
you ─► AlwaysBot (wake word, ears, voice, face, memory, moods)
            │
            ▼
         a brain ──► Symbiont agent ──► model (local or API)
            │              └─► tools, gated by your policies and audited
            ├──────► any OpenAI-compatible endpoint (Ollama, LM Studio, cloud)
            └──────► a coding agent: Claude Code, Codex or Cursor
```

AlwaysBot is the body; the brain is yours to pick.

## Contributing and security

Issues, pull requests and new characters are welcome; see
[Contributing](https://docs.alwaysbot.org/contributing/). Please report security problems
privately, as the [security page](https://docs.alwaysbot.org/security/#reporting-a-vulnerability) describes.

## Credits

Made by [Jascha Wanger](https://jascha.me), including the built-in robot,
cat and Ferris characters. The original Ferris is by Karen Rustad Tölva
([rustacean.net](https://rustacean.net), CC0).

Inspired by [desktop-ai-buddy](https://github.com/gtradigo/desktop-ai-buddy).

## License

Copyright 2026 [Jascha Wanger](https://jascha.me) and AlwaysBot contributors.

Licensed under the [Apache License 2.0](LICENSE). The built-in character art
is under the license named in each pack's `character.toml`. See
[NOTICE](NOTICE).
