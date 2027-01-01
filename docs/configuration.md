# Configuration

Everything lives in one folder: `~/.config/alwaysbot`, or `$ALWAYSBOT_HOME`.

```toml
[bot]
name = "Pixel"
personality = "You are curious, warm and a little playful."   # tips: personality.md
location = "Austin, TX" # optional; goes with every request
units = "auto"          # or "metric", "imperial" (US) or "uk"; see below
clock = "auto"          # or "12h" (3:40 PM) or "24h" (15:40); see below
canvas_tiling = false   # true: a tiling desktop such as Hyprland or Sway may tile the canvas

[brain]
kind = "direct"         # the default for a new install; "symbiont" adds tools
fallback = "claude-code" # optional: used when the main brain cannot be reached
cloud_fallback = "just-the-question"   # or "everything" or "never"; see below

[brain.direct]
base_url = "http://127.0.0.1:11434/v1"
model = "gemma4:e4b"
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
keep_session = false    # true: continue one conversation you can open with `claude --resume`
```

A coding agent acts with the permissions you gave it yourself, read from
its settings for `folder` (your home folder when left out, or AlwaysBot's
own `claude-code` folder while `keep_session` is on); see
[What a coding agent may do](brains.md#what-a-coding-agent-may-do) and
[Keeping one Claude Code conversation](brains.md#keeping-one-claude-code-conversation).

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

## Measurement units

The bot answers in the units you use: metric, US (miles, feet and inches,
pounds, °F) or UK (miles and miles per hour, °C, otherwise metric). That
covers written and spoken answers, cards, the morning brief's weather, and
numbers from tools such as the weather, which answer in metric and are
converted by the bot. Spoken answers say unit marks in words ("72 degrees
Fahrenheit", "20 kilometers per hour").

With `units = "auto"`, the default, AlwaysBot works it out on your computer,
without looking anything up online, in this order:

1. The country in "Where you are" (`location`): a US state or its two-letter
   code ("Austin, TX"), the US, Liberia or Myanmar give US units; England,
   Scotland, Wales, Northern Ireland or the UK give UK units; any other
   place written with a country or region ("Lisbon, Portugal") gives metric.
   A city alone ("Seattle") says nothing, and the next step decides.
2. `LC_MEASUREMENT` or `LC_ALL`, when set (your desktop's region setting).
3. The time zone: a US zone such as `America/Chicago` gives US units,
   `Europe/London` UK units, other zones metric.
4. `LANG`, such as `en_US.UTF-8`, which is often left at a default wherever
   one lives, so it counts last.
5. Otherwise metric.

Settings shows what "Automatic" picked and why, under **Privacy**, "What the
bot is told". Pick Metric, US or UK there, or set `units` under `[bot]`, to
choose yourself. The choice is told to whichever brain answers, also a
cloud fallback that gets just the question; your location is not.

## Time format

Every time AlwaysBot shows or says is written one way: on the 12-hour clock
(3:40 PM) or the 24-hour clock (15:40). That covers the cards the pet holds
up, chat, reminders, do-not-disturb, the morning brief, the activity log and
the clock the bot is told with every message. A time a model writes on a
card is rewritten to your format before it is shown, so a time card never
switches between the two.

With `clock = "auto"`, the default, AlwaysBot works it out on your computer
in this order:

1. GNOME's own clock setting (Settings, Date & Time, Time Format), when it
   was changed from the default.
2. `LC_TIME` or `LC_ALL`, when set: the 12-hour clock for the US, Canada
   (English), Australia, New Zealand, India, the Philippines, Pakistan,
   Bangladesh, Egypt and Saudi Arabia; the 24-hour clock elsewhere.
3. The time zone: a US zone such as `America/Los_Angeles` (and the other
   places above) gives the 12-hour clock, other zones the 24-hour clock.
4. `LANG`, which is often left at a default wherever one lives, so it
   counts last.
5. Otherwise the 24-hour clock.

Settings shows what "Automatic" picked and why, under **Privacy**, "What the
bot is told", next to the units. Pick 12-hour or 24-hour there, or set
`clock` under `[bot]`, to choose yourself. Quiet hours are still typed on
the 24-hour clock (`22:00-07:00`).

Voice settings live under `[voice]`; most of them are in the settings
window and explained on the [voice](voice.md) page:

```toml
[voice]
follow_up_seconds = 8   # listen after a spoken answer, no wake word needed; 0 turns it off
second_language = "de"  # optional: a second language you speak; empty or left out for none
second_voice = "de_DE-thorsten-medium.onnx"   # Piper voice for it, in models/ or a full path
system_voice = true     # with no speech server and no Piper, speak with the system voice (Mac: say; Linux: espeak-ng)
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

## Calls from coding agents

```toml
[agent_calls]
enabled = false         # let coding agents show cards, say lines and ask you things
```

`alwaysbot mcp calls on` and the settings window, under Privacy, set it.
See [Calls from coding agents](agent-calls.md).

## Pictures in answers

```toml
[pictures]
# Pictures from these sites load by themselves; others wait for a click
sites = ["i.discogs.com", "i.scdn.co", "upload.wikimedia.org"]
```

## Updates

```toml
[updates]
check = true            # look for a newer release once a day
channel = "beta"        # "beta" includes pre-releases; "stable" only stable releases
require_signature = false  # true: no download without a signature check by cosign
```

With `check` on, AlwaysBot contacts **api.github.com** at most once a day:
one plain request for the list of releases, carrying nothing but the header
`User-Agent: AlwaysBot/<version>`. It keeps only when it last looked and the
newest version it saw, in `update.json` in its folder. Set `check = false`
(or untick "Look for a newer version once a day" on the settings window's
Privacy tab) and it never looks by itself; `alwaysbot update check` still
looks when you ask. `channel` defaults to `beta` on a beta build and
`stable` on a stable one. With `require_signature = true` a download whose
signature cosign could not check is deleted, also when cosign is not installed.
See [Updates](install.md#updates).

## Morning brief

```toml
[brief]
enabled = false         # give the brief by itself; off by default, it reads calendar and mail
time = "08:00"          # this computer's clock, 24 hours
days = ["mon", "tue", "wed", "thu", "fri"]   # mon to sun
location = ""           # place for the weather; empty uses [bot] location
calendar_from = ""      # files, link or tool; empty: whichever is set up
calendar_files = ""     # an .ics file or folder of them, such as "~/.calendars"
mail_from = ""          # folder, notmuch, imap or tool; empty: whichever is set up
mail_folder = ""        # a Maildir, such as "~/Mail/INBOX"
notmuch_query = ""      # empty: "tag:inbox and tag:unread"
imap_server = ""        # such as "imap.fastmail.com", or "127.0.0.1:1143" for a bridge
imap_user = ""
imap_folder = ""        # empty: INBOX
calendar_tool = ""      # a turned-on MCP tool listing today's events, such as "mcp_calendar_today"
calendar_arguments = "" # fixed arguments for it: one JSON object, or empty
mail_tool = ""          # a turned-on MCP tool listing unread mail, such as "mcp_mailspring_list_unread"
mail_arguments = ""     # fixed arguments for it: one JSON object, or empty

[brief.sources]         # each part can be turned off
calendar = true         # today's events
weather = true          # contacts api.open-meteo.com with the place
reminders = true        # reminders, alarms and timers due today
mail = true             # unread count and the newest senders
```

A private calendar link and the IMAP password live in `keys.env`
(`ALWAYSBOT_CALENDAR_LINK`, `ALWAYSBOT_IMAP_PASSWORD`), set from the
settings window. The tools are ones turned on with `alwaysbot mcp enable`
(see [Programs on your computer, through
MCP](tools.md#programs-on-your-computer-through-mcp)).

The section is left out of the file while it has these defaults. The
sources apply to "brief me" and `alwaysbot brief` too. See
[Morning brief](brief.md).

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
