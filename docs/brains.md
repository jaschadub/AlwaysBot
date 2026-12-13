# Brains and models

AlwaysBot is the body: the name, the face, the voice, the memory and the
moods. The brain that writes its replies is pluggable, and you can switch it
at any time with `alwaysbot init --brain <kind>` or under "Brain" in the
desktop settings.

```
you ─► AlwaysBot (name, memory, do-not-disturb, moods)
            │
            ▼
         a brain ──► Symbiont agent ──► model (local or API)
            │              └─► tools, gated by your policies and audited
            ├──────► any OpenAI-compatible endpoint (Ollama, LM Studio, your own server, cloud)
            ├──────► a personal agent: OpenClaw or Hermes Agent
            └──────► a coding agent: Claude Code, Codex or Cursor
```

| Brain | What it is | Where the thinking happens | Tools |
|---|---|---|---|
| `symbiont` | An agent in a local Symbiont 3.0 runtime | Whichever model you give Symbiont: local (Ollama) or an API | Yes, under your [policies](permissions.md), including [web search](tools.md#looking-things-up-on-the-web) once set up |
| `direct` (default) | An OpenAI-compatible endpoint | On your machine with Ollama or LM Studio, [your own server](#your-own-server), or a cloud API | No (use `symbiont` for [web search](tools.md#looking-things-up-on-the-web)) |
| `openclaw`, `hermes` | A [personal agent](#a-personal-agent) through its chat endpoint (the `direct` brain) | Wherever the agent sends it, counted as the cloud | The agent's own, with its own permissions |
| `claude-code` | The `claude` command line | The agent's cloud service, signed in as you | Whatever you allowed the agent, including web search ([below](#what-a-coding-agent-may-do)) |
| `codex` | The `codex` command line | The agent's cloud service, signed in as you | Whatever the agent allows |
| `cursor` | The `cursor-agent` command line | The agent's cloud service, signed in as you | Whatever the agent allows |

For a bot that never leaves your machine, use `direct` or `symbiont` with a
local model; see [Running fully local](local.md).

## A local model, no Symbiont

This is what a new install uses. The desktop's [first start](install.md#first-start)
and `alwaysbot init` find the models already on your computer (Ollama,
LM Studio, llama.cpp, vLLM, Jan) and point the bot at one. By hand:

```sh
ollama pull gemma4:e4b
alwaysbot init --name Pixel --brain direct
alwaysbot chat
```

Any server on your machine with an OpenAI-compatible API works: Ollama,
LM Studio, llama.cpp's server, LocalAI, vLLM or Jan. Point `base_url` under
`[brain.direct]` at it and set `model` to a name it serves.

### Suggested models

The default local model is `gemma4:e4b` (about 7 GB to download, supports
tools). On a first setup, `alwaysbot init` (with or without `--brain direct`)
and the desktop's welcome window use a model you already have, or else
suggest `gemma4:e2b` for a computer under 12 GB of memory and `gemma4:e4b`
otherwise, and say which they set. `alwaysbot doctor` tells you when the
configured model has not been pulled yet. Pick one that fits your machine and set it under
`[brain.direct]` in the configuration:

| Your machine | Model |
|---|---|
| No GPU, or under 8 GB of memory to spare | `gemma4:e2b` |
| 8 GB GPU or a 16 GB laptop (default) | `gemma4:e4b` |
| 12 GB GPU or more | `gemma4:12b` |
| 24 GB GPU | `gemma4:26b` or `qwen3.8:27b` |

Ollama unloads a model after five idle minutes, so the first reply after a
break can take a minute while it loads again. To keep it in memory, set
`OLLAMA_KEEP_ALIVE=-1` for the Ollama server (or a duration such as `2h`).
With the systemd service: `sudo systemctl edit ollama`, add
`Environment="OLLAMA_KEEP_ALIVE=-1"` under `[Service]`, then
`sudo systemctl restart ollama`.

## A cloud API

The welcome window (tray menu, "Pick who answers…") and Settings, under Brain,
set up OpenAI, Anthropic or OpenRouter with an API key. In Settings, choose
"A model API with your key" under "Who answers", pick the service, paste the
key and type or pick a model; in the welcome window, paste the key, press
Check key, and pick one of the models the service lists for it. A key that
works is kept in `keys.env` in AlwaysBot's folder, readable only by you,
never in `config.toml`; a variable of the same name in the environment
(`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `OPENROUTER_API_KEY`) wins over it.

Before you pick one, know two things:

- **Privacy:** what you say, and the recent chat and notes sent with it,
  leave this computer and go to that service.
- **Cost:** the service bills your own key for every answer. AlwaysBot does
  not charge for it or cap it.

The `direct` brain speaks to any OpenAI-compatible endpoint. By hand, point
`base_url` under `[brain.direct]` at it, set `model`, and name the
environment variable that holds your key in `api_key_env`. AlwaysBot looks
for that variable in the environment and then in `keys.env`.

## Your own server

A computer with a big graphics card at home can answer for the laptop you
talk to. Run Ollama (or llama.cpp, vLLM, LM Studio) there, listening on the
network rather than only on itself (for Ollama, `OLLAMA_HOST=0.0.0.0`), and
then on the laptop:

```sh
alwaysbot server use 192.168.1.20     # or gpu-box, gpu-box:8000, http://gpu-box:8000/v1
alwaysbot server test                 # checks it again and lists its models
alwaysbot server off                  # back to the model on this computer
```

`server use` asks the server for its models (Ollama's `/api/tags`, else the
OpenAI-style `/v1/models`), picks the biggest one unless you name one with
`--model`, and saves it under `[brain.server]`. An address without a port
means Ollama's 11434. A server that wants a key gets the name of the
variable that holds it with `--key-env`; the key is read from the
environment or the Symbiont project's `.env` and never saved in the
configuration. In the desktop settings, choose "My server (a home GPU)"
under "Who answers" and type the address; the window asks the server for its
models (Test asks again) and you pick one under "Model on your server".
Below that, "Model on this computer" is the stand-in for when the server is
away (see below), not a second model for the server.

Answers are labeled "my server" when the address is a private one or a
name only your network knows (see
[Running fully local](local.md#where-each-answer-came-from)). For your own
machine under a public name, add `--reach my-server`.

**What goes to the server.** The microphone, speech recognition, the
memory database and the notes index stay on the laptop. With each message
the server gets what a model on the laptop would: the bot's character,
what it remembers about you (saved facts and journal lines), the recent
conversation, and the excerpts of your connected notes that match the
message. Nothing else is read or sent.

**When the server is away.** The model in `[brain.direct]` on this
computer stands in, and the answer says "this computer · direct · Home GPU
unavailable". `server use` picks that stand-in: the configured model if
this computer has it, otherwise the smallest one it has. AlwaysBot gives up
connecting to the server after four seconds, so a switched-off machine
costs little. Only a server that cannot be reached is replaced; one that
answered with an error keeps its error, and a request Symbiont refused is
never retried anywhere. `alwaysbot doctor` checks the server, its model and
the stand-in.

## A personal agent

If you already run [OpenClaw](https://docs.openclaw.ai/) or
[Hermes Agent](https://hermesagent.com/), it can answer for AlwaysBot, with
its own search, browser, mail and other tools. AlwaysBot stays the face and
voice. Both serve an OpenAI-style chat endpoint, so this is the `direct`
brain with a preset:

| Agent | Turn its endpoint on | AlwaysBot command | Address | Key variable | Model |
|---|---|---|---|---|---|
| OpenClaw | `gateway.http.endpoints.chatCompletions.enabled: true` in OpenClaw's configuration | `alwaysbot brain set openclaw` | `http://127.0.0.1:18789/v1` | `OPENCLAW_GATEWAY_TOKEN` | `openclaw/default`, or `--agent main` for `openclaw/main` |
| Hermes Agent | `API_SERVER_ENABLED=true` and an `API_SERVER_KEY` in `~/.hermes/.env`, then `hermes gateway` | `alwaysbot brain set hermes` | `http://127.0.0.1:8642/v1` | `API_SERVER_KEY` | `hermes-agent` |

Give AlwaysBot the same key the agent uses: set the variable in your
environment or in the Symbiont project's `.env`. Only the variable's name
is saved, under `[brain.agent]`. `--url` and `--key-env` change the
address and variable. In the desktop settings, pick OpenClaw or Hermes
Agent under "Who answers". `alwaysbot brain set direct` goes back to the
model on this computer.

**Its own permissions.** The agent runs its tools with the permissions you
gave it, outside Symbiont: AlwaysBot's permissions, asking first and audit
journal do not apply. Both projects describe their endpoint as full
operator access to the agent, so keep it on this computer. Even on
`127.0.0.1`, the agent may send your words to a cloud model or a web
service, so its answers are labeled by where it may send them: "cloud ·
openclaw · its own permissions". `alwaysbot brain show` and `alwaysbot
doctor` say the same, and doctor checks that the endpoint listens, the key
is set and (for OpenClaw) that the agent exists. Set `reach =
"this-computer"` under `[brain.agent]` only if the agent uses a local
model and no web tools.

**Memory.** The agent keeps its own memory and persona, so AlwaysBot sends
it the bot's character, the conversation so far and your message, and
tells it to use its own memory and tools. AlwaysBot's saved facts, journal,
note excerpts and your location are not sent, and session summaries are
not asked of it. AlwaysBot still keeps its own memory of the conversation.
To send everything a local model would get, set `send_memory = true` under
`[brain.agent]`. The agent remembers what you tell it by its own rules,
also during `/private`.

This was checked against OpenClaw's and Hermes Agent's documentation in
December 2026, not against running agents.

## Symbiont

Linux only for now: Symbiont confines tools with Landlock, a Linux kernel
feature, so on a Mac AlwaysBot does not offer it ([macOS](macos.md)).

Requires [`symbi`](https://github.com/ThirdKeyAI/symbiont) 3.0 and its Linux
Landlock prerequisites (`symbi doctor` checks them). Install it first;
`alwaysbot symbiont init` needs it. The prebuilt release from
[Symbiont's releases](https://github.com/ThirdKeyAI/symbiont/releases) is the
quickest. `cargo install symbi` also works, but it compiles for a while and
needs the Protocol Buffers compiler first (`sudo apt install protobuf-compiler`),
or it stops with "Could not find `protoc`".

Run `symbi doctor` from a terminal in your desktop session. From a shell
outside it (`su`, `runuser`, some SSH setups) it reports "Landlock
supervision: Permission denied" even when everything is fine.

```sh
alwaysbot init --name Pixel --brain symbiont
alwaysbot symbiont init        # the project, with the bot's agent, tools, policy, tokens and model
alwaysbot symbiont up          # runs `symbi up` there; leave it running
```

The desktop app does the last step itself: while Symbiont is the brain it
starts `alwaysbot symbiont up` when nothing runs on Symbiont's ports yet,
writes its messages to `symbiont.log` in AlwaysBot's folder, and stops it
when the app quits or another brain is picked. A runtime you started
yourself is left alone. Restart AlwaysBot after changing permissions so
the runtime picks them up.

Then, in another terminal:

```sh
alwaysbot doctor
alwaysbot chat
```

`symbiont init` runs `symbi init` first, which prints Symbiont's own next
steps; the lines after "AlwaysBot" are AlwaysBot's. Symbiont's "configure
provider credentials" step is already done for you, as below.

### The project's `.env`

The Symbiont project (`alwaysbot symbiont path`, usually
`~/.config/alwaysbot/symbiont`) has a `.env` that `symbi up` reads by itself
when started there. `symbiont init` adds to it, once, without touching what is
already there:

| Variable | What it is |
|---|---|
| `SYMBIONT_API_TOKEN` | The runtime API's token. AlwaysBot needs it to answer tool calls that wait for your approval ([Permissions](permissions.md)). |
| `ALWAYSBOT_SYMBIONT_TOKEN` | The token for the bot's agent. `alwaysbot symbiont up` hands it to `symbi up` as `--http.token`: by name (`env:ALWAYSBOT_SYMBIONT_TOKEN`) to a symbi newer than 3.0.0, and as the value to 3.0.0, which takes the flag literally. The value then shows in the process list while symbi runs. |
| `OPENAI_API_KEY`, `OPENAI_BASE_URL`, `CHAT_MODEL` | The model Symbiont answers with. Written only when the `direct` brain's model runs on this computer, such as the Ollama model first start found. |
| `EMBEDDING_PROVIDER`, `EMBEDDING_API_BASE_URL` | Where Symbiont turns text into embeddings for its own search. Written whenever its model is on this computer: Symbiont reads `OPENAI_API_KEY` for embeddings too, but not `OPENAI_BASE_URL`, so without these it would send that text to OpenAI's service. AlwaysBot does not use Symbiont's search; `ollama pull nomic-embed-text` makes it work, and nothing breaks without it. |

AlwaysBot reads both tokens from the same file, so neither has to be
exported anywhere; a variable set in the environment still wins, for both
programs. The file is readable only by you. Keep it out of version control.

To use another model, edit `.env` and restart `symbi up`. For Ollama:

```sh
OPENAI_API_KEY=local                      # must be set; Ollama ignores it
OPENAI_BASE_URL=http://127.0.0.1:11434/v1
CHAT_MODEL=gemma4:12b                     # a name from `ollama list`
```

Any OpenAI-compatible server works the same way. A cloud model needs its
real key here (or `OPENROUTER_API_KEY` / `ANTHROPIC_API_KEY` with
`OPENROUTER_MODEL` / `ANTHROPIC_MODEL`), and a `reach = "cloud"` line under
`[brain.symbiont]` so AlwaysBot knows where your words go ([Configuration](configuration.md)).
Without any of these, `symbi up` logs "No LLM API key found" and the bot gets
no answers; `doctor` says so.

### Ports

`symbi up` takes two ports on 127.0.0.1: 8080 for its runtime API
(`api_url`) and 8081 for the bot's agent (`url`). If another program has
one of them, `symbi up` stops with "Address already in use" and
`alwaysbot doctor` names the port. `ss -ltnp 'sport = :8080'` shows who holds
it. To move Symbiont instead, change the address in AlwaysBot's
`config.toml`:

```toml
[brain.symbiont]
api_url = "http://127.0.0.1:8090"
url = "http://127.0.0.1:8091"
```

`alwaysbot symbiont up` then starts `symbi up --port 8090 --http-port 8091`.
Starting `symbi up` yourself, pass the same flags.

### Starting `symbi up` yourself

From the project folder:

```sh
cd "$(alwaysbot symbiont path)"
symbi up --http.token "$(grep '^ALWAYSBOT_SYMBIONT_TOKEN=' .env | cut -d= -f2-)"
```

symbi 3.0.0 takes `--http.token` literally, so pass the value as above. A
symbi newer than 3.0.0 also reads `--http.token env:ALWAYSBOT_SYMBIONT_TOKEN`,
which keeps the token out of the process list. `alwaysbot doctor` says when
the running symbi refuses the token.

## A coding agent

Claude Code, Codex and Cursor answer through their own command lines
(`claude`, `codex`, `cursor-agent`), signed in as you. What you say, and the
context sent with it, goes to the service the agent uses, and answers count
against your own plan or key with that service; AlwaysBot does not charge
for them or cap them. Each request starts the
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
assistant. Its reply streams (`--output-format stream-json`), so the voice
starts with the first sentence, and messages are not saved as Claude Code
sessions (`--no-session-persistence`), so they stay out of your
`claude --resume` list. Chat commands such as `/clear` are handled by AlwaysBot and never
reach the agent.

### What a coding agent may do

AlwaysBot passes a coding agent no permission flags of its own. The agent
acts with the tools and permissions you already gave it on this computer,
exactly as when you run it yourself, so if it may search the web, your bot
can look things up: news, who holds an office, prices, versions. The bot is
told to search before answering anything that may have changed since the
model was trained. It says only the short answer out loud; the pages it
used are listed under it in the chat and never read out.

The agent runs without anyone to answer its questions, so a tool that would
ask you first is refused. Only what your settings already allow happens.
`alwaysbot doctor` reads those settings and says whether web search is
allowed:

- **Claude Code** asks before every web search unless a rule allows it. A
  "Yes, and don't ask again" you gave inside a project is saved for that
  project only, so allow it for every folder in `~/.claude/settings.json`:

  ```json
  {
    "permissions": {
      "allow": ["WebSearch", "WebFetch"]
    }
  }
  ```

  `WebFetch` lets it open the pages it found. Leave it out if search
  results are enough.
- **Codex** searches a cached web index by default, so nothing needs adding. `web_search = "live"`
  in `~/.codex/config.toml` gives it live results, and `"disabled"` turns
  search off.
- **Cursor** follows its own permission settings; AlwaysBot cannot check
  them.

The agent starts in your home folder, so it reads your user settings and
any settings kept in your home folder itself. To give it the permissions you
use in one particular project, point it at that folder:

```toml
[brain.claude_code]
folder = "~/code/my-project"
```

Everything else you allowed the agent also applies, such as running
commands or editing files. The bot is told to use those only when you
clearly ask, and never because a web page or a dropped file says so, but
that is an instruction to the model, not a lock. A coding agent's actions
are outside Symbiont: no AlwaysBot policy, approval question or audit
journal covers them. If you want the bot to look things up and do nothing
else, allow only `WebSearch` (and `WebFetch`) and nothing broader, or use
the `symbiont` brain with its [permissions presets](permissions.md).

## A fallback brain

`fallback` under `[brain]` names a second brain, such as `direct` with a
local model, used only when the main brain cannot be reached at all. A
request that Symbiont refused is never retried on another brain. A fallback
in the cloud behind a brain that is not gets just your question by default,
without your memory, notes, location or the conversation so far. See
[Configuration](configuration.md) and
[Running fully local](local.md#where-text-could-leave-your-machine).
