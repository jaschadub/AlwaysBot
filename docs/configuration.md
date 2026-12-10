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

## Updates

```toml
[updates]
check = true            # look for a newer release once a day
channel = "beta"        # "beta" includes pre-releases; "stable" only stable releases
```

With `check` on, AlwaysBot contacts **api.github.com** at most once a day:
one plain request for the list of releases, carrying nothing but the header
`User-Agent: AlwaysBot/<version>`. It keeps only when it last looked and the
newest version it saw, in `update.json` in its folder. Set `check = false`
(or untick "Look for a newer version once a day" on the settings window's
Privacy tab) and it never looks by itself; `alwaysbot update check` still
looks when you ask. `channel` defaults to `beta` on a beta build and
`stable` on a stable one. See [Updates](install.md#updates).

## Where the pet lives

```toml
[pet]
monitor = "follow"      # "follow", "primary", or a monitor's name such as "DP-1"
workspace = "follow"    # "follow" (every workspace) or "stay" (one workspace)
```

Both work on Hyprland; on other desktops the pet stays where the desktop put
it. See [Pet mode](pet-mode.md#monitors-and-workspaces).

`alwaysbot init` or the desktop's [first start](install.md#first-start) writes this file, the desktop settings window edits the
settings people change most, and `alwaysbot doctor` checks it. The pages on
[voice](voice.md#tuning), [brains](brains.md), [tools](tools.md),
[memory and notes](memory.md) and [do-not-disturb](personality.md#do-not-disturb)
cover the other sections.
