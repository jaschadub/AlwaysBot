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
ollama pull gemma4:12b
alwaysbot init --name Pixel --brain direct
alwaysbot chat
```

Any server on your machine with an OpenAI-compatible API works: Ollama,
LM Studio, llama.cpp's server, LocalAI, vLLM or Jan. Point `base_url` under
`[brain.direct]` at it and set `model` to a name it serves.

### Suggested models

The default local model is `gemma4:12b` (about 8 GB to download, supports
tools). `alwaysbot doctor` tells you when the configured model has not been
pulled yet. Pick one that fits your machine and set it under
`[brain.direct]` in the configuration:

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

The welcome window (tray menu, "Pick who answers…") and Settings, under Brain,
set up OpenAI, Anthropic or OpenRouter with an API key: paste the key, press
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

## Symbiont

Requires [`symbi`](https://github.com/ThirdKeyAI/symbiont) 3.0 and its Linux
Landlock prerequisites (`symbi doctor` checks them).

```sh
alwaysbot init --name Pixel --brain symbiont
alwaysbot symbiont init        # the project, with the bot's agent, tools, policy, tokens and model
alwaysbot symbiont up          # runs `symbi up` there; leave it running
```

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
| `ALWAYSBOT_SYMBIONT_TOKEN` | The token for the bot's agent. `alwaysbot symbiont up` passes it as `--http.token env:ALWAYSBOT_SYMBIONT_TOKEN`. |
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
symbi up --http.token env:ALWAYSBOT_SYMBIONT_TOKEN
```

`env:NAME` needs a `symbi` from December 2026 or later; an older one takes
it as the token itself. With an older one, pass the value from `.env`.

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
