<p align="center">
  <img src="docs/assets/logo.svg" width="112" alt="AlwaysBot logo: a dark rounded square with two smiling eyes and a smile">
</p>

<h1 align="center">AlwaysBot</h1>

<p align="center"><strong>A desktop buddy you talk to, not type at. Local if you want it, all of it.</strong></p>

<p align="center">
  <a href="https://github.com/jaschadub/AlwaysBot/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/jaschadub/AlwaysBot/ci.yml?branch=main&label=CI&logo=github" alt="CI status"></a>
  <a href="https://github.com/jaschadub/AlwaysBot/releases"><img src="https://img.shields.io/github/v/release/jaschadub/AlwaysBot?include_prereleases&label=release&color=5fd6e6" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0"></a>
  <a href="https://docs.alwaysbot.org/"><img src="https://img.shields.io/badge/docs-docs.alwaysbot.org-orange" alt="Documentation"></a>
  <a href="https://docs.alwaysbot.org/install/"><img src="https://img.shields.io/badge/platforms-Linux%20%C2%B7%20Windows%2011%20%C2%B7%20macOS%20(experimental)-555" alt="Platforms: Linux, Windows 11 and macOS (experimental)"></a>
  <a href="https://docs.alwaysbot.org/local/"><img src="https://img.shields.io/badge/runs-fully%20local-2ea44f" alt="Can run fully local"></a>
  <a href="https://characters.alwaysbot.org/"><img src="https://img.shields.io/badge/characters-store-ffd166" alt="Character store"></a>
</p>

<h3 align="center">
  <a href="https://docs.alwaysbot.org/">Docs</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="https://docs.alwaysbot.org/voice/">Voice</a> ·
  <a href="https://docs.alwaysbot.org/brains/">Brains</a> ·
  <a href="https://docs.alwaysbot.org/pet-mode/">Pet mode</a> ·
  <a href="https://alwaysbot.org/">Website</a>
</h3>

<p align="center">
  <img src="docs/images/desktop-pet.gif" width="960" alt="A desktop with a terminal and a browser showing the AlwaysBot GitHub page. Left alone, the robot pet rides a zip line and fires itself out of a cannon, then vanishes; Ferris the crab floats up on a balloon and drifts down under a parachute, then rides a zip line; Gopher swings on a rope">
</p>

Give it a name and say "hey Pixel." It looks up, listens and answers out
loud, and if you talk over it, it stops and listens. Leave it alone and it
gets up to things: it rides a zip line across your windows, fires itself out
of a cannon, floats off on a balloon and dances when your music plays. The
wake word, the ears, the voice and the brain can all run on your own
computer, with nothing sent anywhere.

- **It hears you:** a wake word taught with your own voice and double-checked before it wakes, whisper.cpp ears, a Kokoro or Piper voice, and echo canceling so you can cut in mid-sentence, right through your laptop speakers. Spoken answers stay short; links and details land on a card beside it.
- **Bring any brain:** a local model (Ollama, LM Studio, llama.cpp), the GPU box in your closet, an OpenAI, Anthropic or OpenRouter key, a personal agent (OpenClaw, Hermes Agent), or the coding agent you already use (Claude Code, Codex, Cursor, opencode). It always says which model really answered, and whether that was this computer, your server or the cloud.
- **A buddy with a body:** a character with moods that walks your screen, sits on your windows, gets dizzy when you shake it and sweats when your computer works hard. Choose from 20 characters in the [character store](https://characters.alwaysbot.org/) or [make your own](characters/SKILL.md) with their own signature moves and props, like the locker Blobby naps in. Prefer a bot that stays put? Pick the simple window.
- **Hand it things:** drop a file, a link or selected text on it to get a summary, a note or a question answered. Ask about what you copied, what is on your screen or a notification you missed, and it reads your Obsidian or other notes folder too.
- **Handles the small stuff:** repeating reminders, timers, "take a note," web search, a morning brief of your day, a heads-up before meetings or when mail arrives from someone, and "next song" or "pause the music."
- **Knows when to be quiet:** it mutes itself during Zoom, Meet or Discord calls, keeps quiet over a film, waits while a full-screen window is up, respects quiet hours, and mute really closes the microphone. Text-only works too.
- **You stay in charge:** tools run inside [Symbiont](https://symbiont.dev) under your policy, changes ask first, an activity log shows what it did and reached, and you can see, edit, forget and back up everything it remembers.

> **Status:** 0.4.0-rc.3 for Linux, Windows 11 and Mac (the Windows app is new, the Mac app is experimental, and neither is signed by Microsoft or Apple yet). Voice is still being tried on more hardware; please report rough edges. [What's new](https://docs.alwaysbot.org/roadmap/#new-in-040-rc3).

## Quick start

On Linux (64-bit x86) or an Apple silicon Mac:

```sh
curl -fsSLO https://alwaysbot.org/install.sh
less install.sh             # read it first
bash install.sh             # --dry-run shows what it would do
```

The script picks the right signed package, checks it and runs `alwaysbot
doctor`. Then open AlwaysBot from your app launcher: it finds the models on
your computer (or offers to download one) and says hello. Give it a voice
under Settings, **Voice**. No local model? An API key or a coding agent you
already have works too.

On **Windows 11**, run the
[installer](https://docs.alwaysbot.org/install/#windows). On **Hyprland** or
Sway without a launcher, run `alwaysbot-desktop`; window rules and key binds
are in [Wayland and Hyprland](https://docs.alwaysbot.org/wayland/).

Packages, signature checks and building from source are in
[Install](https://docs.alwaysbot.org/install/); setting up voice by hand is
in [Voice](https://docs.alwaysbot.org/voice/#setting-up).

## Documentation

Everything else lives at **[docs.alwaysbot.org](https://docs.alwaysbot.org/)**
(and in [`docs/`](docs/README.md)): [running fully local](https://docs.alwaysbot.org/local/),
[the face](https://docs.alwaysbot.org/desktop/),
[Wayland and Hyprland](https://docs.alwaysbot.org/wayland/),
[macOS](docs/macos.md),
[Windows](docs/windows.md),
[permissions](https://docs.alwaysbot.org/permissions/),
[tools and web search](https://docs.alwaysbot.org/tools/),
[memory and notes](https://docs.alwaysbot.org/memory/),
[personality](https://docs.alwaysbot.org/personality/),
[configuration](https://docs.alwaysbot.org/configuration/),
[troubleshooting](https://docs.alwaysbot.org/troubleshooting/) and the
[roadmap](https://docs.alwaysbot.org/roadmap/).

## Contributing

Issues, pull requests and new characters are welcome; see
[Contributing](https://docs.alwaysbot.org/contributing/). Please report
security problems privately, as the
[security page](https://docs.alwaysbot.org/security/#reporting-a-vulnerability)
describes.

## Credits and license

Made by [Jascha Wanger](https://jascha.me), including the built-in robot,
cat and Ferris characters. The original Ferris is by Karen Rustad Tölva
([rustacean.net](https://rustacean.net), CC0).

Copyright 2026 Jascha Wanger and AlwaysBot contributors. Licensed under the
[Apache License 2.0](LICENSE); built-in character art is under the license
named in each pack's `character.toml`. See [NOTICE](NOTICE).
