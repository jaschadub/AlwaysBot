# Running fully local

Everything AlwaysBot does can run on your own computer: hearing its name,
understanding you, thinking, answering out loud, remembering and looking
things up in your notes. Cloud services are options you can add, and none
of them is used unless you choose it.

## Optional current weather in Direct chat

Set `chat_weather = true` under `[brief]` in `config.toml` and restart
AlwaysBot. This is off by default and independent of scheduled briefs.
Ask “What is the weather in London?” or “What is the weather?” followed
by a city and US state code such as “Pasadena, CA”. Use a comma before
state codes that are also words, such as “Portland, OR”. The follow-up
needs chat history and must be the next message in the same session
within five minutes.

AlwaysBot sends the place to Open-Meteo for geocoding and the coordinates
for current conditions. The lookup skips private chat, attachments and
messages restricted to the chosen brain. It leaves general web search off
if you have it off.

## What runs where

| Part | Runs | Cloud option |
|---|---|---|
| Wake word (rustpotter-ng) | On your machine, always | None |
| Speech recognition (whisper.cpp) | On your machine, built in | None |
| Echo canceling for talking over the bot (WebRTC AEC3) | On your machine, built in | None |
| The bot's voice | Kokoro in a local speech server, or Piper | Any OpenAI-style speech server you point it at |
| The brain | A local model through Ollama or LM Studio, directly or inside Symbiont, or [your own server](brains.md#your-own-server) at home | An API endpoint, a coding agent (Claude Code, Codex, Cursor, opencode), which runs on its maker's service, or a [personal agent](brains.md#a-personal-agent) (OpenClaw, Hermes Agent) |
| Memory | A SQLite file in `~/.config/alwaysbot` | None |
| Your notes | Searched on your machine | None; excerpts go to the brain you chose |
| Face, pet, moods, do-not-disturb, clock | On your machine | None |
| Tools (Symbiont brain only) | Reading the folders you shared | The weather tool asks Open-Meteo; your own web APIs go where you point them |

The voice and speech recognition models are downloaded once. After that, one
thing goes out without your asking: once a day AlwaysBot asks
`api.github.com` whether there is a newer release. The request carries its
version number and nothing about you, though GitHub sees your network address, as any site
does. To turn it off, untick "Look for a newer version once a day" on the
Privacy tab in Settings, or set it in `config.toml` ([Updates](install.md#updates)):

```toml
[updates]
check = false
```

Everything else that leaves is something you chose or turned on; see
[Where text could leave your machine](#where-text-could-leave-your-machine).

## A fully local setup

1. A local model:
   ```sh
   ollama pull gemma4:e4b
   alwaysbot init --name Pixel --brain direct
   ```
   [Brains and models](brains.md#a-local-model-no-symbiont) has a model for
   every size of machine.
2. A local voice: the Kokoro speech server, kept to this computer by
   `127.0.0.1:`, and the Whisper model for speech recognition:
   ```sh
   docker run -d --restart unless-stopped --name kokoro \
     -p 127.0.0.1:8880:8880 ghcr.io/remsky/kokoro-fastapi-cpu:latest
   mkdir -p ~/.config/alwaysbot/models && cd ~/.config/alwaysbot/models
   curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin
   ```
   Or use Piper, which needs no server; see [Voice](voice.md).
3. Its wake word, in your own voice:
   ```sh
   alwaysbot wake train
   ```
4. Start it with `alwaysbot-desktop` and say "hey Pixel". Every step works
   without the ones after it: with the Whisper model alone, press the
   microphone button and read the answer.

`alwaysbot doctor` shows the brain, model and voice in use and where each
runs, so you can check that nothing points elsewhere.

## Where each answer came from

AlwaysBot sorts every brain and speech server into one of three places, from
its address:

| Place | Means |
|---|---|
| This computer | A loopback address such as `127.0.0.1` or `localhost` |
| My server | A private network address (`192.168.x.x`, `10.x.x.x`, Tailscale's `100.64.x.x`), or a name only your network knows (`gpu-box`, `*.local`, `*.lan`, `*.home.arpa`, `*.ts.net`) |
| Cloud | Anything else, every coding agent (Claude Code, Codex, Cursor, opencode, unless you [mark it local](brains.md#opencode)), and a personal agent (OpenClaw, Hermes Agent) even on this computer, since it may send your words on |

The desktop chat puts the place and the brain under every answer, such as
"this computer · direct", and an answer from the cloud stands out in amber.
The terminal chat, the face and `alwaysbot listen` add a line whenever an
answer did not come from this computer. `alwaysbot brain show` and
`alwaysbot doctor` say where the main brain, the fallback and the speech
server run.

Ollama can also list models that it runs in its own cloud, with names ending
in `:cloud` or `-cloud`. They count as the cloud, although the address is
your own.

When [your own server](brains.md#your-own-server) is away and the model on
this computer answers instead, the label ends in "Home GPU unavailable",
and the terminal shows it too.

An address that hides where it runs, such as your own server under a public
name, or a `symbi up` given a cloud model, is set with a `reach` line; see
[Configuration](configuration.md).

## Local with Symbiont

The Symbiont brain adds tools and permissions and still runs locally:
`alwaysbot symbiont init` gives `symbi up` the local model the `direct` brain
uses, in the project's `.env` (see [Brains and models](brains.md#the-projects-env)).

Its starter tools include `find_place` and `weather`, which ask
[Open-Meteo](https://open-meteo.com) when you ask about the weather. To keep
every call on your machine, turn them off with a `forbid` line in your own
`.cedar` file in the Symbiont project's `policies/` folder:

```cedar
forbid(principal, action == Action::"tool_call::weather", resource);
forbid(principal, action == Action::"tool_call::find_place", resource);
```

or switch to `alwaysbot symbiont permissions locked`, which allows talk
only. [Home Assistant](home.md) is reached on your own network. A tool for
another service there is added with `alwaysbot tools add-api --local`; see
[Time, weather and web APIs](tools.md).

## Where text could leave your machine

Only through the choices below, each of which you make yourself:

- a brain that is a cloud API, a coding agent, a personal agent or a model
  Ollama runs in its cloud;
- your own server, which gets each message's prompt over your network
  (see [Your own server](brains.md#your-own-server));
- a fallback brain in the cloud, used only when the main brain cannot be
  reached;
- a speech server address that is not on this computer (the bot's replies go
  there to be spoken);
- a web tool, with the Symbiont brain and a preset that allows it;
- the weather in the chat or the [morning brief](brief.md), and live
  [canvas](canvas.md) sheets, which ask the service they are from;
- a picture in an answer: from [a few known sites](configuration.md#pictures-in-answers)
  it loads by itself, from any other only when you click it.

Your location (`location` under `[bot]`), your notes excerpts, your memory
and the conversation so far go only to the main brain you chose. With a
local brain they stay home.

A fallback in the cloud behind a local main brain gets just your question:
the bot's name and personality, the time, and what you just said. It does
not get your memory, notes, location or earlier messages, and it is told
that it cannot see them. Journal entries, which are made from the
conversation, are never sent to it. The answer is marked "just the
question". To change that, set `cloud_fallback` under `[brain]` to
`everything` or `never`, with `alwaysbot brain cloud-fallback` or in the
settings window.
