# Configuration

Everything lives in one folder: `~/.config/alwaysbot`, or `$ALWAYSBOT_HOME`.

```toml
[bot]
name = "Pixel"
personality = "You are curious, warm and a little playful."   # tips: personality.md

[brain]
kind = "direct"         # the default for a new install; "symbiont" adds tools
fallback = "claude-code" # optional: used when the main brain cannot be reached
cloud_fallback = "just-the-question"   # or "everything" or "never"; see below

[brain.direct]
base_url = "http://127.0.0.1:11434/v1"
model = "gemma4:12b"
api_key_env = ""        # name of the environment variable holding an API key

[brain.server]          # your own server; `alwaysbot server use <address>` writes it
on = true               # off: the model in [brain.direct] answers, and the address stays
base_url = "http://192.168.1.20:11434/v1"
model = "qwen3.8:27b"
api_key_env = ""

[brain.agent]           # a personal agent; `alwaysbot brain set openclaw|hermes` writes it
on = false
preset = "openclaw"     # or "hermes"
base_url = "http://127.0.0.1:18789/v1"
model = "openclaw/default"
api_key_env = "OPENCLAW_GATEWAY_TOKEN"
send_memory = false     # true also sends what the bot remembers and matching notes

[brain.claude_code]
model = "haiku"         # "" leaves it to the agent; a command may place it with {model}
folder = "~"            # where the agent starts; it uses your own permissions for that folder
```

A coding agent acts with the permissions you gave it yourself, read from
its settings for `folder` (your home folder when left out); see
[What a coding agent may do](brains.md#what-a-coding-agent-may-do).

While `[brain.agent]` is on, the `direct` brain answers with the agent;
otherwise, while `[brain.server]` is on, with your server, and the model in
`[brain.direct]` stands in when the server cannot be reached. See
[Your own server](brains.md#your-own-server) and
[A personal agent](brains.md#a-personal-agent).

A fallback is only used when the main brain cannot be reached at all. A request
that Symbiont refused is never retried on another brain.

When the main brain runs on your computer or your own server and the fallback
runs in the cloud, `cloud_fallback` decides what the fallback gets. The
default, `just-the-question`, sends what you just said with the bot's name,
personality and the time, and nothing else. `everything` sends the whole
request, and `never` does not use the fallback at all. Set it with
`alwaysbot brain cloud-fallback <choice>` or in the settings window. See
[Running fully local](local.md#where-text-could-leave-your-machine).

Every brain table takes an optional `reach` line (`this-computer`,
`my-server` or `cloud`) for when its address does not show where it runs,
such as your own server under a public name, or a `symbi up` that was given a
cloud model:

```toml
[brain.symbiont]
reach = "cloud"
```

`alwaysbot init` or the desktop's [first start](install.md#first-start) writes this file, the desktop settings window edits the
settings people change most, and `alwaysbot doctor` checks it. The pages on
[voice](voice.md#tuning), [brains](brains.md), [tools](tools.md),
[memory and notes](memory.md) and [do-not-disturb](personality.md#do-not-disturb)
cover the other sections.
