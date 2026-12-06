# Configuration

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
model = "gemma4:12b"
api_key_env = ""        # name of the environment variable holding an API key

[brain.claude_code]
model = "haiku"         # "" leaves it to the agent; a command may place it with {model}
```

A fallback is only used when the main brain cannot be reached at all. A request
that Symbiont refused is never retried on another brain.

`alwaysbot init` writes this file, the desktop settings window edits the
settings people change most, and `alwaysbot doctor` checks it. The pages on
[voice](voice.md#tuning), [brains](brains.md), [tools](tools.md),
[memory and notes](memory.md) and [do-not-disturb](personality.md#do-not-disturb)
cover the other sections.
