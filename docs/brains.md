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
            ├──────► any OpenAI-compatible endpoint (Ollama, LM Studio, cloud)
            └──────► a coding agent: Claude Code, Codex or Cursor
```

| Brain | What it is | Where the thinking happens | Tools |
|---|---|---|---|
| `symbiont` | An agent in a local Symbiont 3.0 runtime | Whichever model you give Symbiont: local (Ollama) or an API | Yes, under your [policies](permissions.md) |
| `direct` (default) | An OpenAI-compatible endpoint | On your machine with Ollama or LM Studio, or a cloud API | No |
| `claude-code` | The `claude` command line | The agent's cloud service, signed in as you | Whatever the agent allows |
| `codex` | The `codex` command line | The agent's cloud service, signed in as you | Whatever the agent allows |
| `cursor` | The `cursor-agent` command line | The agent's cloud service, signed in as you | Whatever the agent allows |

For a bot that never leaves your machine, use `direct` or `symbiont` with a
local model; see [Running fully local](local.md).

## A local model, no Symbiont

This is what a new install uses. The desktop's [first start](install.md#first-start)
and `alwaysbot init` find the models already on your computer (Ollama,
LM Studio, llama.cpp, vLLM, Jan) and point the bot at one. By hand:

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

## A cloud API

The `direct` brain speaks to any OpenAI-compatible endpoint. Point
`base_url` under `[brain.direct]` at it, set `model`, and name the
environment variable that holds your key in `api_key_env` (the key itself
never goes in the configuration file).

## Symbiont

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
[Permissions](permissions.md)). Then, in another terminal with both variables
set the same way:

```sh
alwaysbot chat
```

Symbiont picks its model from its usual environment variables. For a local
Ollama: `OPENAI_API_KEY=ollama`, `OPENAI_BASE_URL=http://localhost:11434/v1`,
`CHAT_MODEL=gemma4:12b`.

## A coding agent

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

## A fallback brain

`fallback` under `[brain]` names a second brain, such as `direct` with a
local model, used only when the main brain cannot be reached at all. A
request that Symbiont refused is never retried on another brain. A fallback
in the cloud behind a brain that is not gets just your question by default,
without your memory, notes, location or the conversation so far. See
[Configuration](configuration.md) and
[Running fully local](local.md#where-text-could-leave-your-machine).
