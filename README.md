# AlwaysBot

A local, always-on desktop AI buddy that you name yourself. It remembers you
across sessions, can stay quiet when you ask, and runs inside
[Symbiont](https://symbiont.dev) so you decide what it may touch on your
machine.

> **Status: early.** The core, the brains, memory, do-not-disturb and a text
> chat work today. Voice (wake word, speech recognition, speech output) and
> the desktop face are next. See [Roadmap](#roadmap).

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

Requires Rust 1.82 or newer. Linux is the supported platform for now.

```sh
cargo install --path crates/alwaysbot-cli

alwaysbot init                 # name your bot, pick a brain
alwaysbot doctor               # see what is missing
alwaysbot chat                 # talk to it in the terminal
```

### With a local model, no Symbiont

```sh
ollama pull llama3.2:3b
alwaysbot init --name Pixel --brain direct
alwaysbot chat
```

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
`CHAT_MODEL=llama3.2:3b`.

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
model = "llama3.2:3b"
api_key_env = ""        # name of the environment variable holding an API key
```

A fallback is only used when the main brain cannot be reached at all. A request
that Symbiont refused is never retried on another brain.

## Roadmap

- Voice: wake word built from your bot's name, local speech recognition and
  speech output, spoken sentence by sentence.
- A small always-on-top face with moods, a tray menu and a settings window.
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
| `alwaysbot-core` | Configuration, state machine, do-not-disturb, memory, reply parsing |
| `alwaysbot-brain` | The `Brain` trait, its backends and the shared turn logic |
| `alwaysbot` (`crates/alwaysbot-cli`) | The command line |
| `symbiont/` | The agent, tools and policy presets installed into the Symbiont project |

## Credits

Inspired by [desktop-ai-buddy](https://github.com/gtradigo/desktop-ai-buddy).

## License

Apache-2.0
