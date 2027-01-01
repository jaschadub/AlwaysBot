# Brains and models

AlwaysBot is the body: name, face, voice, memory and moods. The brain that
writes its replies is yours to pick, and you can switch it any time under
**Brain** in Settings or with `alwaysbot init --brain <kind>`.

```
you ─► AlwaysBot (wake word, ears, voice, face, memory, moods)
            │
            ▼
         a brain ──► Symbiont agent ──► model (local or API)
            │              └─► tools, gated by your policies and audited
            ├──────► any OpenAI-compatible endpoint (Ollama, LM Studio, cloud)
            └──────► a coding agent: Claude Code, Codex, Cursor or opencode
```

| Brain | What answers | Tools |
|---|---|---|
| `direct` (default) | A local model (Ollama, LM Studio, …), [your own server](#your-own-server) or a [cloud API](#a-cloud-api) | None |
| `symbiont` | Any of those, inside a local [Symbiont](#symbiont) runtime | Yes, under your [permissions](permissions.md), including [web search](tools.md#looking-things-up-on-the-web) |
| `openclaw`, `hermes` | A [personal agent](#a-personal-agent) you already run | The agent's own |
| `claude-code`, `codex`, `cursor`, `opencode` | A [coding agent](#a-coding-agent) you already use, signed in as you | Whatever you allowed the agent |

For a bot that never leaves your computer, use `direct` or `symbiont` with
a local model ([Running fully local](local.md)).

## A local model, no Symbiont

This is what a new install uses. The [first start](install.md#first-start)
finds the models already on your computer (Ollama, LM Studio, llama.cpp,
vLLM, Jan, [Unsloth](#unsloth)) and picks one. By hand:

```sh
ollama pull gemma4:e4b
alwaysbot init --name Pixel --brain direct
```

Later, `alwaysbot brain find` looks again and lets you pick.

Any OpenAI-compatible server on your computer works: set `base_url` and
`model` under `[brain.direct]`.

### Suggested models

| Your computer | Model |
|---|---|
| No GPU, or under 8 GB of memory to spare | `gemma4:e2b` |
| 8 GB GPU or a 16 GB laptop (default) | `gemma4:e4b` |
| 12 GB GPU or more | `gemma4:12b` |
| 24 GB GPU | `gemma4:26b` or `qwen3.8:27b` |

Ollama unloads a model after five idle minutes, so the first answer after a
break is slow. To keep it loaded, run `sudo systemctl edit ollama`, add
`Environment="OLLAMA_KEEP_ALIVE=-1"` under `[Service]`, then `sudo
systemctl restart ollama`.

### Unsloth

[Unsloth](https://unsloth.ai/docs/basics/api) runs models on your computer
and wants an access token from every program that uses them:

1. Load a model in Unsloth. AlwaysBot offers only loaded models.
2. In Unsloth, open **Settings**, **API & Deploy**, **Access tokens** and
   press **Create token**.
3. In AlwaysBot, open **Pick a model or service…** under Brain in the
   settings (or the welcome window on a first start), paste the token and
   press **Connect**. In a terminal, `alwaysbot brain find` asks for it.

The token is kept in `keys.env` in AlwaysBot's folder, readable only by
you; `UNSLOTH_API_KEY` in the environment wins over it. AlwaysBot looks on
port 8888, and on 8000 for Unsloth's Docker image. For another port, set
`base_url`, `model` and `api_key_env = "UNSLOTH_API_KEY"` under
`[brain.direct]`.

Unsloth can run Python, a terminal and web searches of its own, which
AlwaysBot's [permissions](permissions.md) do not cover. AlwaysBot turns
them off in every request it sends. Symbiont sends its own requests, so if
you point Symbiont at Unsloth, start Unsloth with `--disable-tools`.

Unsloth on another computer works as [your own server](#your-own-server):
`alwaysbot server use gpu-box:8888 --key-env UNSLOTH_API_KEY`.

## A cloud API

The welcome window and Settings (**Who answers**, "A model API with your
key") set up OpenAI, Anthropic or OpenRouter: pick the service, paste the
key, pick a model. The key is kept in `keys.env` in AlwaysBot's folder,
readable only by you; `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` or
`OPENROUTER_API_KEY` in the environment wins over it.

- **Privacy:** what you say, with the recent chat and notes sent with it,
  goes to that service.
- **Cost:** the service bills your key. AlwaysBot does not charge or cap it.

Any other OpenAI-compatible service works by hand: `base_url`, `model` and
`api_key_env` (the name of the variable holding the key) under
`[brain.direct]`.

## Your own server

A computer with a big graphics card at home can answer for your laptop.
Run Ollama (or llama.cpp, vLLM, LM Studio) there, listening on the network
(for Ollama, `OLLAMA_HOST=0.0.0.0`), then on the laptop:

```sh
alwaysbot server use 192.168.1.20     # or gpu-box, gpu-box:8000, http://gpu-box:8000/v1
alwaysbot server test                 # check it and list its models
alwaysbot server off                  # back to the model on this computer
```

Or in Settings: **Who answers**, "My server (a home GPU)". `server use`
picks the biggest model unless you give `--model`; `--key-env` names a
variable holding a key, if the server wants one.

The server gets what a local model would: the bot's character, what it
remembers about you, the recent chat and matching note excerpts. The
microphone, memory and notes index stay on the laptop.

When the server is away, the model on this computer answers instead, and
the answer says "Home GPU unavailable".

## A personal agent

If you already run [OpenClaw](https://docs.openclaw.ai/) or
[Hermes Agent](https://hermesagent.com/), it can answer for AlwaysBot with
its own tools, while AlwaysBot stays the face and voice.

| Agent | Turn on its endpoint | Then | Key variable |
|---|---|---|---|
| OpenClaw | `gateway.http.endpoints.chatCompletions.enabled: true` in its configuration | `alwaysbot brain set openclaw` (`--agent main` for another agent) | `OPENCLAW_GATEWAY_TOKEN` |
| Hermes Agent | `API_SERVER_ENABLED=true` and an `API_SERVER_KEY` in `~/.hermes/.env`, then `hermes gateway` | `alwaysbot brain set hermes` | `API_SERVER_KEY` |

Set the key variable in your environment or the Symbiont project's `.env`.
Or pick the agent under **Who answers** in Settings.
`alwaysbot brain set direct` goes back.

- **Its own permissions:** the agent uses its tools with the permissions you
  gave it. AlwaysBot's permissions and asking first do not apply, and its
  answers are labeled "cloud · its own permissions", since it may send your
  words to a cloud model.
- **Memory:** the agent gets the bot's character and the conversation, but
  not AlwaysBot's saved facts, journal or notes. Set `send_memory = true`
  under `[brain.agent]` to send those too.

## Symbiont

The `symbiont` brain runs the bot as an agent in a local
[Symbiont](https://github.com/ThirdKeyAI/symbiont) 3.0 runtime, so it can
use tools under your [permissions](permissions.md). Linux only: Symbiont
confines tools with Landlock, a Linux kernel feature.

Install `symbi` 3.0.1 or newer first (AlwaysBot refuses older ones, which
show the bot's token in the process list); `symbi doctor` checks its prerequisites (run it in a
terminal of your desktop session: from `su` or some SSH shells it reports
"Landlock supervision: Permission denied" anyway). The prebuilt release from
[Symbiont's releases](https://github.com/ThirdKeyAI/symbiont/releases) is the
quickest; `cargo install symbi` needs `sudo apt install protobuf-compiler`
first. Then:

```sh
alwaysbot init --name Pixel --brain symbiont
alwaysbot symbiont init        # the project: agent, tools, policy, tokens, model
```

Or in the desktop app, with `symbi` installed: pick Symbiont in the welcome
window or in Settings, **Brain**, and press **Set up Symbiont**.

The desktop app starts Symbiont by itself while it is the brain (its log is
`symbiont.log` in AlwaysBot's folder) and stops it on quit. Restart
AlwaysBot after changing permissions. Without the desktop app, run
`alwaysbot symbiont up` and leave it running.

### The project's `.env`

The Symbiont project (`alwaysbot symbiont path`) has a `.env`, readable only
by you, that `symbiont init` fills once:

| Variable | What it is |
|---|---|
| `SYMBIONT_API_TOKEN`, `ALWAYSBOT_SYMBIONT_TOKEN` | AlwaysBot's key for the runtime, and the token for the bot's agent |
| `OPENAI_API_KEY`, `OPENAI_BASE_URL`, `CHAT_MODEL` | The model Symbiont answers with, when it runs on this computer |
| `EMBEDDING_PROVIDER`, `EMBEDDING_API_BASE_URL` | Keep Symbiont's own embeddings on this computer too |

To use another model, edit `.env` and restart. For Ollama:

```sh
OPENAI_API_KEY=local                      # must be set; Ollama ignores it
OPENAI_BASE_URL=http://127.0.0.1:11434/v1
CHAT_MODEL=gemma4:12b
```

For a cloud model, put its real key here and add `reach = "cloud"` under
`[brain.symbiont]` in AlwaysBot's configuration so answers are labeled
right. With no model set, the bot gets no answers and `doctor` says so.

### Ports

Symbiont takes 127.0.0.1:8080 (runtime) and 8081 (the bot's agent). If
another program holds one, `doctor` names it. To move Symbiont:

```toml
[brain.symbiont]
api_url = "http://127.0.0.1:8090"
url = "http://127.0.0.1:8091"
```

### Starting `symbi up` yourself

```sh
cd "$(alwaysbot symbiont path)"
symbi up --http.token env:ALWAYSBOT_SYMBIONT_TOKEN --api-keys-file .symbiont/api-keys.json
```

Add `--port` and `--http-port` if you moved the ports. AlwaysBot has its own
key in the runtime's key store (`.symbiont/api-keys.json`, made by `alwaysbot
symbiont init` or `up` with `symbi api-key create`), and no token shows in
the process list. `alwaysbot doctor` says when the running symbi refuses the
token.

## A coding agent

Claude Code, Codex, Cursor and opencode answer through their own command
lines (`claude`, `codex`, `cursor-agent`, `opencode`), signed in as you.
What you say goes to that agent's service, and answers count against your
own plan.

```sh
alwaysbot init --name Pixel --brain claude-code
alwaysbot brain model sonnet                      # Claude Code: haiku (default), sonnet or opus
alwaysbot brain model --brain codex gpt-6.1-terra # any name the agent knows
alwaysbot brain model --brain opencode ollama/qwen3:8b
```

### opencode

[opencode](https://opencode.ai) is open source and works with many
providers, including models on your own computer through Ollama or LM
Studio, so it needs no subscription to one company. AlwaysBot runs
`opencode run` with the providers and model you set up in opencode.
Name a model as `provider/model`; `opencode models` lists the ones it
knows. Without a model, opencode uses its own default.

AlwaysBot counts opencode as the cloud, since it cannot tell which
provider a model goes to. When yours is a local model, say so:

```toml
[brain.opencode]
model = "ollama/qwen3:8b"
reach = "this-computer"
```

Each answer is saved as a session in opencode, like any `opencode run`.

Each question starts the agent once, so a quick model is better than a
clever one. Claude Code answers as your bot, not as a coding assistant,
and by default its chats stay out of your `claude --resume` list.

### Keeping one Claude Code conversation

Off by default. Turn it on to have Claude Code continue one saved
conversation instead of starting fresh for every message, so you can see
it, or pick it up yourself, in Claude Code:

```sh
alwaysbot brain keep-session on                   # in AlwaysBot's own claude-code folder
alwaysbot brain keep-session on --folder ~/bot    # or in a folder you pick
alwaysbot brain keep-session                      # says where it is
alwaysbot brain keep-session off                  # back to a fresh run per message
```

Or tick "Keep one ongoing conversation" under Claude Code on the settings
window's Brain tab. Then, in that folder, `claude --resume` lists the
conversation as "AlwaysBot". Without a folder of your own it is AlwaysBot's
`claude-code` folder (`~/.config/alwaysbot/claude-code`); Claude Code only
lists a session in the folder it was started in.

- The first message starts the conversation with what was said so far;
  later ones send only the new message, since Claude Code already holds
  the rest. What the bot remembers about you is still sent every time, as
  part of its instructions.
- Claude Code can lose messages when one conversation is used by two
  programs at once. While you have it open (`claude agents` lists it), the
  bot answers on an unsaved copy, so neither side loses anything; those
  answers do not appear in the saved conversation.
- `/clear` starts a new conversation. Older ones stay in Claude Code's
  list; delete them there. The bot's journal entries never go into it.
- Messages you type in Claude Code yourself become part of the
  conversation the bot continues, though not of the bot's own memory.

### What a coding agent may do

AlwaysBot adds no permissions of its own: the agent can do exactly what you
already allowed it on this computer. If it may search the web, your bot can
look things up, and it is told to search before answering anything that
may have changed. Anything that would ask you first is refused, since
nobody is there to answer. `alwaysbot doctor` says whether web search is
allowed:

- **Claude Code:** allow search for every folder in
  `~/.claude/settings.json`:
  ```json
  { "permissions": { "allow": ["WebSearch", "WebFetch"] } }
  ```
  `WebFetch` lets it open the pages it found.
- **Codex** searches by default (`web_search = "live"` in
  `~/.codex/config.toml` for live results).
- **Cursor** follows its own settings, which AlwaysBot cannot check.
- **opencode** opens web pages by default, and searches the web only when
  its `websearch` tool is on (`OPENCODE_ENABLE_EXA=1`, or opencode's own
  provider). Anything set to `"ask"` under `permission` in
  `~/.config/opencode/opencode.json` is refused and ends the answer, so
  set what the bot should use to `"allow"`. AlwaysBot never passes
  `--auto`.

The agent starts in your home folder. To use one project's settings, set
`folder = "~/code/my-project"` under `[brain.claude_code]` (or the agent's
own table).

Anything else you allowed the agent, such as running commands or editing
files, applies too. The bot is told to do those only when you clearly ask,
but that is an instruction, not a lock, and nothing in Symbiont covers it.
For a bot that only looks things up, allow only `WebSearch` and
`WebFetch`, or use the `symbiont` brain.

Claude Code brings its own skills and plugins too. Since it starts in your
home folder, it sees those installed for your whole account (user scope),
not those of one project, and a skill's script runs only if you allowed that
command in Claude Code's settings. To have AlwaysBot ask you instead, give
the skill to the bot ([Skills](skills.md)).

When Claude Code starts something long in the background, the desktop app
lets it finish after the answer, for up to three hours, and the bot tells you
how it went. It ends with AlwaysBot: quit the app and the job stops, and the
bot says so at the next start. In the terminal, and with the other coding
agents, nothing goes on after the answer. When a reply promises to come back
and nothing is there to do it, the chat says so.

## A fallback brain

`fallback` under `[brain]` names a second brain, such as `direct` with a
local model, used only when the main one cannot be reached. A cloud
fallback gets only your question, without memory, notes or the
conversation ([Running fully local](local.md#where-text-could-leave-your-machine)).
