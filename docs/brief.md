# Morning brief

Once a morning the bot sums up your day in one or two short sentences:

> Morning. Three meetings, first at 9:30. 12 degrees and rain later. Two
> reminders, and 5 unread emails, one from Dana.

The details come on a card the pet holds up and on the
[Info Sheet](pet-mode.md): each event with its time and place, the
weather's high and low, the reminders due today, and the senders and
subjects of the newest unread messages, with links to Google Calendar and
Gmail. Links and details are only shown, never read out.

It is off until you turn it on, because it reads your calendar and mail.

## Turning it on

In the settings window, on the **Bot** tab, under **Morning brief**: tick
"A short summary of the day, every morning", pick the time and the days,
and untick what you do not want in it. Or in `config.toml`:

```toml
[brief]
enabled = true
time = "08:00"                                  # this computer's clock, 24 hours
days = ["mon", "tue", "wed", "thu", "fri"]      # mon to sun
location = ""                                   # empty: "Where you are" ([bot] location)

[brief.sources]
calendar = true
weather = true
reminders = true
mail = true
```

## When it comes

At the time you set, on the days you picked, once a day. If the computer
was off or asleep then, it still comes up to four hours later; after that
it waits for the next day. A change to or from daylight saving time moves
nothing: on the morning the clock skips an hour, a brief set inside that
hour comes right after it, and on the morning an hour repeats it still
comes once.

- **You are at the computer and free:** the bot says the short line and
  shows the card and the sheet.
- **You are away, or busy** (do-not-disturb or quiet hours, a call, the
  microphone muted): the pet carries it as an envelope, quietly, until you
  open it. When you are back (you click, type or talk to the bot, or on
  Hyprland the mouse pointer moves) it brings the envelope to you with a
  knock. Click the envelope or poke the pet to open it.
- **Text-only chat:** nothing is said out loud; the line, card and sheet
  are shown.

Any time, say or type **"brief me"**, **"morning brief"** or **"what's my
day"**, or pick **Morning brief** in the tray menu. That works whether or
not the brief is turned on, with the same sources. From a terminal:

```sh
alwaysbot brief          # put it together now and print it
alwaysbot brief --next   # when the next one comes by itself
```

## Where each part comes from

| Part | From | What leaves this computer |
|---|---|---|
| Calendar | today's events, read through [gog](tools.md#calendar-and-mail) | gog's own request to Google |
| Weather | [Open-Meteo](https://open-meteo.com), for `location` | the place name (or coordinates) |
| Reminders | AlwaysBot's own reminders, alarms and timers due today | nothing |
| Mail | the number of unread messages in the inbox, and the newest three senders and subjects, through gog | gog's own request to Google |

**No model sees any of it.** The brief is put together on this computer
from fixed sentences, so it works with no brain running at all, and your
calendar and mail never reach a model, local or cloud.

**Calendar and mail** run gog the same narrow way as the
[calendar and mail tools](tools.md#calendar-and-mail): read only
(`--readonly`, `--gmail-no-send`), no prompts, one exact gog command
allowed per call, explicit arguments and no shell, and without AlwaysBot's
tokens or model keys in its environment. Mail asks gog only for the sender
and subject of unread inbox messages (`is:unread in:inbox`, at most 20),
never their text. The account is the one you picked with `alwaysbot google
connect`, else gog's default. You do not need to give the bot's tools
access (`google connect`) for the brief; gog only has to be installed and
signed in:

```sh
gog auth add you@gmail.com --services calendar,gmail --readonly
```

See [Installing gog on Ubuntu](tools.md#calendar-and-mail), and the note
there on Google's rules for AI tools, which do not apply to the brief
because no model drives gog for it.

**Weather** comes from Open-Meteo, which needs no account or key: the
place is looked up at `geocoding-api.open-meteo.com` (by its first part,
so "Lisbon, Portugal" looks up "Lisbon") and the forecast comes from
`api.open-meteo.com`, the same two addresses as the bot's weather tool.
Write coordinates (`location = "38.72, -9.14"`) to skip the lookup.
Temperatures are in degrees Celsius.

**When a part is missing** (gog not installed or not signed in, no place
for the weather) it is left out, and the brief says once, in the chat,
how to set it up. The sheet always says which parts could not be read.
A part that fails on a given morning (no network, gog too slow) is left
out of that brief only.

## What is kept

- `brief.json` in AlwaysBot's folder: the day of the last brief that came
  by itself, and which setup hints were already shown. It is in
  [backups](backup.md).
- Each brief adds one line to the [activity log](activity.md): kind
  "Brief", which parts were read (such as "calendar, weather, reminders,
  mail"), and why it was allowed: "your setting: brief" when it came by
  itself, "you asked for it" when you asked. It is labeled "cloud" when the weather was
  fetched, since the place went to Open-Meteo, and "this computer"
  otherwise. In a `/private` conversation only the kind is kept. The brief
  itself is not saved in the conversation or memory.

## Not tested yet

The scheduling, the words, the source handling and the envelope have
tests. There was no Google account, no gog and no network to Open-Meteo
here: calendar and mail were tried with a stand-in `gog` that prints the
same JSON shapes, and the weather with a stand-in server. Bringing the
envelope when the pointer moves is Hyprland only and untested there.
