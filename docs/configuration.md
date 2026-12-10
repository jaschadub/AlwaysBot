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

[brain.claude_code]
model = "haiku"         # "" leaves it to the agent; a command may place it with {model}
folder = "~"            # where the agent starts; it uses your own permissions for that folder
```

A coding agent acts with the permissions you gave it yourself, read from
its settings for `folder` (your home folder when left out); see
[What a coding agent may do](brains.md#what-a-coding-agent-may-do).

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

Voice settings live under `[voice]`; most of them are in the settings
window and explained on the [voice](voice.md) page:

```toml
[voice]
follow_up_seconds = 8   # listen after a spoken answer, no wake word needed; 0 turns it off
second_language = "de"  # optional: a second language you speak; empty or left out for none
second_voice = "de_DE-thorsten-medium.onnx"   # Piper voice for it, in models/ or a full path
```

See [Answering back without the wake word](voice.md#answering-back-without-the-wake-word)
and [A second language](voice.md#a-second-language), which also says how to
download a Piper voice for it.

Help with what you copied, questions about your screen and noticing
notifications each have a section; see
[Clipboard, screen and notifications](context.md#configuration):

```toml
[clipboard]
enabled = true          # asks before every read unless you said always

[screenshot]
enabled = true          # asks every time
vision_model = ""       # a model for pictures on the direct brain's server
ocr = true              # tesseract for brains that cannot see pictures

[notifications]
enabled = false
ignore = ["Spotify"]    # programs never looked at
only = []               # when set, only these programs
keep_minutes = 30       # kept in memory only, this long
```

`alwaysbot init` or the desktop's [first start](install.md#first-start) writes this file, the desktop settings window edits the
settings people change most, and `alwaysbot doctor` checks it. The pages on
[voice](voice.md#tuning), [brains](brains.md), [tools](tools.md),
[memory and notes](memory.md) and [do-not-disturb](personality.md#do-not-disturb)
cover the other sections.
