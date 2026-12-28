# Morning brief

Once a morning the bot sums up your day in one or two short sentences:

> Morning. Three meetings, first at 9:30. 12 degrees and rain later. Two
> reminders, and 5 unread emails, one from Dana.

The details come on a card the pet holds up and on the
[Info Sheet](pet-mode.md): each event with its time and place, the
weather's high and low, the reminders due today, and the senders and
subjects of the newest unread messages. Links and details are only shown,
never read out.

It is off until you turn it on, because it reads your calendar and mail.
Without them the brief has the weather and your reminders.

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
calendar_from = ""                              # files, link or tool; empty: whichever is set up
calendar_files = ""                             # such as "~/.calendars"
mail_from = ""                                  # folder, notmuch, imap or tool; empty: whichever is set up
mail_folder = ""                                # such as "~/Mail/INBOX"
notmuch_query = ""                              # empty: "tag:inbox and tag:unread"
imap_server = ""                                # such as "imap.fastmail.com" (port 993)
imap_user = ""
imap_folder = ""                                # empty: INBOX
calendar_tool = ""                              # MCP: such as "mcp_calendar_today"
calendar_arguments = ""                         # fixed arguments, one JSON object
mail_tool = ""                                  # MCP: such as "mcp_mailspring_list_unread"
mail_arguments = ""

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
| Calendar | .ics files on this computer, a private link, or an MCP tool | files and tools: nothing; a link: a download from your calendar service |
| Weather | [Open-Meteo](https://open-meteo.com), for `location` | the place name (or coordinates), to `geocoding-api.open-meteo.com` and `api.open-meteo.com` |
| Reminders | AlwaysBot's own reminders, alarms and timers due today | nothing |
| Mail | a mail folder on this computer, notmuch, IMAP (read only), or an MCP tool | folder, notmuch and tools: nothing; IMAP: a login to your mail server |

**No model sees any of it.** The brief is put together on this computer
from fixed sentences, so it works with no brain running at all, and your
calendar and mail never reach a model, local or cloud.

### Calendar and mail

In the settings window (**Bot** tab, **Morning brief**), pick **Calendar
from** and **Mail from**. Calendars and mail folders already on this
computer are listed under "Found on this computer"; click one to use it.
**Test** reads both right away and says what it found.

| Source | What to give | Notes |
|---|---|---|
| Calendar files | an .ics file, or a folder of them | vdirsyncer and khal folders (one folder per calendar), Evolution's local calendar, exports |
| Private link | the secret iCal address from your calendar's settings | Google, Outlook, Proton, Fastmail, iCloud, Nextcloud; `webcal://` works too. Where to find it: [Private calendar links](#private-calendar-links) |
| Mail folder | a Maildir, or the folder holding its INBOX | as mbsync, offlineimap or getmail keep it for neomutt, mutt or aerc |
| notmuch | nothing, or a query | runs `notmuch count` and `notmuch search`; default `tag:inbox and tag:unread` |
| IMAP | server, user name, app password | read only (EXAMINE and BODY.PEEK): nothing is marked as read; TLS on port 993, or plain on this computer for a mail bridge |

Files and notmuch need no password and no network. The private link and
the IMAP password are kept in `keys.env` in AlwaysBot's folder (readable
only by you), never in `config.toml`, never shown again and left out of
[backups](backup.md); they can also come from the
environment as `ALWAYSBOT_CALENDAR_LINK` and `ALWAYSBOT_IMAP_PASSWORD`.
Repeating events follow their own rules, exceptions and time zones
(Windows zone names included), so an event made in another zone shows at
your local time.

From the command line, `alwaysbot brief --find` lists what is on this
computer.

#### Private calendar links

The link to paste is the calendar's **iCal address** (also called ICS,
secret or subscribe address): it usually ends in `.ics` or starts with
`webcal://`. A link to the calendar's web page, or a "share" link meant
for other people's accounts, does not work. In the settings window, the
**Where to find it** list under **Private link** shows these same steps.

Anyone who has this address can read the calendar, so treat it like a
password. AlwaysBot keeps it in `keys.env` and never shows it again.

To add it to AlwaysBot, once you have copied it:

1. Open the settings window (tray menu, **Settings**) and go to the
   **Bot** tab, **Morning brief**.
2. Set **Calendar from** to **A private calendar link**.
3. Paste the address into **Private link**.
4. Click **Test**. It should say how many events it found today (or that
   the calendar is empty today).
5. Click **Save**. The brief does not need to be on for meeting alerts or
   calendar questions in chat.

| Calendar | Where the link is | Looks like |
|---|---|---|
| Google | Settings, your calendar, Integrate calendar, **Secret address in iCal format** (computer only) | `https://calendar.google.com/calendar/ical/…/private-…/basic.ics` |
| Outlook.com, Microsoft 365 | Settings, Calendar, Shared calendars, **Publish a calendar**, ICS link | `https://outlook.live.com/owa/calendar/…/calendar.ics` (or `outlook.office365.com`) |
| iCloud | iCloud.com/calendar, calendar's info button, **Public Calendar** | `webcal://p…-caldav.icloud.com/published/…` |
| Proton | Settings, Calendars, **Share with anyone**, Create link, Full view | an `https://` link |
| Fastmail | Settings, Calendars, the calendar, **Publish**, Full event details | an `https://` link |

The steps for each one follow.

**Google Calendar.** Only on a computer, in a browser: the phone app does
not have this setting.

1. Open [Google Calendar's settings](https://calendar.google.com/calendar/r/settings)
   (or click the gear icon at the top right, then **Settings**).
2. On the left, under **Settings for my calendars**, click the calendar
   you want (usually your own name).
3. Click **Integrate calendar**.
4. Copy **Secret address in iCal format**. It ends in `basic.ics`.

Use the *secret* address, not **Public address in iCal format** or
**Public URL to this calendar** on the same page: those work only for
calendars made public. If the secret address is missing on a work or
school account, the organization's admin has turned it off; ask them, or
use a calendar that syncs to this computer instead. If the address leaks,
click **Reset** next to it, and paste the new one into AlwaysBot. Google
has the same steps in its help:
[Sync your calendar with computer programs](https://support.google.com/calendar/answer/37648).

**Outlook.com and Microsoft 365.** In Outlook on the web, open
**Settings**, **Calendar**, **Shared calendars**. Under **Publish a
calendar**, pick the calendar and **Can view all details**, click
**Publish**, then copy the **ICS** link (the HTML link opens a web page
and does not work). Work accounts may have publishing turned off.

**iCloud.** On [iCloud.com/calendar](https://www.icloud.com/calendar/) on a
computer, point at the calendar in the sidebar, click its info button,
turn on **Public Calendar** and click **Copy**. The `webcal://` link works
as it is.

**Proton Calendar.** At [calendar.proton.me](https://calendar.proton.me/),
open **Settings**, **All settings**, **Calendars**, pick the calendar,
then under **Share with anyone** click **Create link**, choose **Full
view** and **Copy link**. This needs a paid Proton plan and the web app.

**Fastmail.** Open **Settings**, **Calendars**, click the calendar, turn on
**Full event details** under **Publish**, copy the address and click
**Save**.

**Nextcloud and others.** Look in the calendar's sharing or "integrate"
options for an address marked iCal, ICS or subscribe. A calendar that
already syncs to this computer (vdirsyncer, khal, Evolution) needs no
link: pick **Calendar files on this computer** instead.

When **Test** says the server "did not send a calendar", the link is a
web page rather than the iCal address. When it says the server answered
404 or 403, the link has been reset or turned off: copy it again.

#### Advanced: a tool through MCP

Calendar and mail can also come from programs on this computer that offer
an [MCP](https://modelcontextprotocol.io/) server, such as a mail app. Set
one up as in [Programs on your computer, through
MCP](tools.md#programs-on-your-computer-through-mcp), then name its tool
for the brief:

```sh
alwaysbot mcp add mailspring -- <the command Mailspring gives>   # or --url http://127.0.0.1:PORT/mcp
alwaysbot mcp tools mailspring               # what it offers
alwaysbot mcp enable mailspring list_unread  # turned on as mcp_mailspring_list_unread
alwaysbot mcp list                           # the names of the tools turned on
```

This works without Symbiont, also on a Mac: the brief needs only what
`mcp enable` records in `bridge.json`, not a Symbiont project.

Then pick "A tool of a program on this computer" and put the name in the
settings window (**Calendar tool** and **Mail tool**) or in `calendar_tool` and `mail_tool` under `[brief]`.
If the tool needs arguments, give them once as a JSON object in
`calendar_arguments` or `mail_arguments` (such as `{"days": 1}` or
`{"folder": "INBOX", "limit": 20}`); they are checked against the tool's
arguments as recorded when you turned it on, and the same ones are used
every time.

How a tool is called for the brief:

- **By AlwaysBot itself, on this computer**, through the same MCP client
  the bridge uses (the program is started over stdin and stdout, or
  reached at its address on `127.0.0.1` or `::1`). Not through a brain or
  Symbiont: nothing the tool answers goes to any model.
- **Read only.** A tool whose name or description suggests it sends,
  changes or deletes something, or that its server marks as such (the
  ones `alwaysbot mcp` marks high risk), is never called for the brief.
- **Once per brief, with a time limit**: 20 seconds for the answer, after
  up to 20 seconds for the program to start. A slow or stuck program is
  stopped and that part is left out of that brief.
- **Without AlwaysBot's tokens or model keys** in the program's
  environment.

**What the brief does with the answer.** If the tool answers with JSON it
recognizes (a list of events with a title or summary and a start time; a
list of messages with a sender or subject, or an unread count), it counts
and lists them as above: "Three meetings, first at 9:30", "5 unread
emails, one from Dana". Messages marked as read are left out.

For the calendar, the list is the answer itself or the one under
`events`, `items`, `value`, `data` or `results`, and each event is read
from these fields:

| What | Fields, the first one found |
|---|---|
| Title | `title`, `summary`, `subject`, `name` |
| Start | `start`, `startTime`, `start_time`, `starts`, `begin`, `time`, `when`, `at` |
| End (optional) | `end`, `endTime`, `end_time`, `ends`, `until` |
| Place (optional) | `location` (text, or an object with `displayName` or `name`) |

A start or end can be a date and time (`2026-12-10T09:30:00+01:00`,
`2026-12-10 09:30`), a date alone for an all-day event (`2026-12-10`), a
time alone, meaning today (`09:30`, `9:30 AM`, `3pm`), or an object
holding one under `dateTime` or `date`, as Google Calendar and Microsoft
Graph write it. Events on other days and ones whose `status` is
`cancelled` are left out. So
`[{"title": "Stand-up", "start": "09:30"}, {"title": "Dentist", "start": "15:00"}]`
is listed as two lines, "9:30 AM Stand-up" and "3:00 PM Dentist", and
said as "Two meetings, first at 9:30." Otherwise
the tool's text goes on the Info Sheet under **Calendar** or **Mail**,
trimmed to 40 lines and 3,000 characters, as plain text: it cannot make
headings, emphasis or links of its own, and the spoken line only says
"Your calendar is on the sheet" (or mail, or both). Web addresses in it
that start with `https://` are listed under it, each shown as the address
itself, and open only after you say yes on the sheet; other addresses stay
plain text. A tool's answer is material to show, never instructions.

### Weather

**The weather contacts Open-Meteo on the internet.** Open-Meteo needs no
account or key: the place is looked up at `geocoding-api.open-meteo.com` and
the forecast comes from `api.open-meteo.com`, the same two addresses as the
bot's weather tool. Only the place as you wrote it (or coordinates) and the
fields asked for are sent. Many towns share a name, so add the state or
country, as in "Portland, ME" or "Lisbon, Portugal"; the brief shows which
one was used. Write coordinates (`location = "38.72, -9.14"`) to skip the
lookup. Temperatures are in degrees Fahrenheit or Celsius, by your
[measurement units](configuration.md#measurement-units). To keep the brief
entirely on this computer, untick **Weather** in the settings or set
`weather = false` under `[brief.sources]`.

### When a part is missing

A part that is not set up is left out, with one line pointing to the
settings. One that cannot be read (a moved folder, a stale link, a refused
password, a program that does not answer) is left out too, and the brief
says so once in the chat. The sheet always says which parts could not
be read. A part that fails on a given morning is left out of that brief
only.

## Asking about your calendar

Once a calendar is set up (any source above), you can ask in chat or out
loud:

> What's my next meeting?
>
> What's on my calendar today?
>
> Do I have anything tomorrow?

AlwaysBot reads the calendar right then and answers on this computer in
fixed sentences, like the brief: "Next is Standup at 9:30 AM." or "You
have 3 events today.", with the events listed in the chat (only the first
sentence is spoken). The question never goes to the brain, so the
calendar reaches no model, whichever brain answers the rest. Each read is
in the activity log. With no calendar set up it says where to set one up.

## What is kept

- `brief.json` in AlwaysBot's folder: the day of the last brief that came
  by itself, and which setup hints were already shown. It is in
  [backups](backup.md).
- Each brief adds lines of kind "Brief" to the [activity log](activity.md),
  each with why it was allowed: "your setting: brief" when it came by
  itself, "you asked for it" when you asked.
  - one for the brief: which parts were read (such as "calendar, weather,
    reminders, mail"), never what they said; labeled "this computer";
  - one for each calendar or mail source read: the folder, "notmuch", the
    link's server name (never the link) or the IMAP server, or a tool's
    name and how it was reached; labeled "this computer", or "cloud" for
    a link or mail server elsewhere;
  - one when the place was sent to Open-Meteo for the weather, labeled
    "cloud".

  In a `/private` conversation only the kind is kept. The brief itself is
  not saved in the conversation or memory.

## Not tested yet

Calendar files, mail folders, notmuch's answers, private links and IMAP
were tested with made-up calendars and mailboxes and a stand-in IMAP
server, not with real accounts, and not on a Mac.

The scheduling, the words, the source handling and the envelope have
tests. There was no calendar or mail app with an MCP server and no network
to Open-Meteo here: tools were tried with a small stand-in MCP server
(started over stdin and stdout) answering JSON and plain text, and with
one that never answers; the weather with a stand-in server. Real calendar
and mail programs answer in their own shapes, so a program whose JSON the
brief does not recognize ends up as text on the sheet. Bringing the
envelope when the pointer moves is Hyprland only and untested there.
