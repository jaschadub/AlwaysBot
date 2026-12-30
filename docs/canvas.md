# The canvas

The canvas is a desk for answers worth keeping. A table, a plan or a list
lands on it as a **card** you can work with: tick things off, sort a table,
type a note, move it aside, come back to it tomorrow. Your bot stays where it
is on the screen, and you talk with it there, out loud, or by typing anywhere
on the canvas. A card is also called a sheet; both words work.

![The canvas with five cards, and a line typed on it that makes another](images/canvas.png)

It is off until you open it: choose **Canvas** in the tray menu, say "open
the canvas", type `/canvas`, or run `alwaysbot-desktop --canvas` (good for a
key bind). While it is open, long answers land there instead of on the Info
Sheet. Close it and everything is as before; your sheets stay for next time.

The canvas is a window like the Info Sheet: it opens beside the bot and has
no frame. Drag it by its top bar, resize it at the right edge, the bottom or
the corner (double-click the corner for the usual size), and pin it with 📌
to keep it in front. The size is remembered. Esc or ✕ closes it.

On a tiling desktop such as Hyprland or Sway the canvas floats too. To have it
tiled like your other windows, turn on **Let a tiling desktop tile the canvas**
in Settings, under **Look**; see
[Wayland and Hyprland](wayland.md).

## Getting things onto it

| Say or type | What comes up |
|---|---|
| "compare three tents for rainy weather on the canvas" | The answer, written by your brain, as a sheet |
| "pie chart of the votes", "show that as a bar chart" | A chart, drawn from the numbers in your brain's answer |
| "put that on the canvas" | The bot's last answer |
| "show my day on the canvas" | Today's and tomorrow's calendar |
| "put this computer on the canvas" | How busy the processor and memory are, live |
| "show my reminders on the canvas" | Reminders; also "watches" and "what you did" |
| "weather", "weather in Lisbon" | The weather now and the next days, [live](#live-sheets) |
| "issues from owner/name" | A GitHub repository's open issues, live |
| "cve feed" | What a [tool you turned on](tools.md#programs-on-your-computer-through-mcp) answers, live |
| "this computer's log", "show ~/build.log" | A [log](#logs-and-events), live |
| "my agents", "Claude Code sessions" | What your [other agents](#other-agents) are doing, live |
| "Spotify", "what's playing", "make me a card that controls Spotify" | The [music card](#music) |
| "timer", "world clock for London and Tokyo", "quick controls", "news from example.com", "copies and downloads", "builds from owner/name", "home controls" | A [card with buttons](#cards-with-buttons) |
| "make me a card with …", "bitcoin price", "currency converter", "log my water", "kanban board" | [Your own item](canvas-items.md): you describe it, and shape it until it is right |
| "a note called Gifts", "a checklist for the trip" | An empty note or list to fill in |

**Type anywhere on the canvas**, or click an empty spot first. A line opens
there and says, while you type, what Enter will do: "Makes a card. From
Kraken. No brain is asked." The card lands where you typed. Anything the
canvas does not do itself goes straight to the bot, which answers where it
stands; the line says so first, and whether your words leave this computer.

While the canvas is open, the bot's chat and your voice understand the same
requests: "show eth price" makes the card there too. In the chat, a bare word
or a question stays a question: "bitcoin" or "how is the weather?" is
answered, not put on a card. While the canvas is closed, name it: "show my
day on the canvas".

**+** at the bottom left shows pictures of the cards there are, with your own
[items](canvas-items.md) and your tools. The pictures hold made-up contents.
Type to find one; Enter takes the first.

Any brain works. It writes Markdown as always, and AlwaysBot turns tables,
`- [ ]` lines, "Name: 42%" lines and values over time into parts you can
use. What it does not recognize stays the text it was. Under a title or a
heading with "pie chart" or "bar chart" in it, names with numbers are drawn as
that chart, also from `alwaysbot canvas put`. A pie of shares that do not add
up to 100% shows what is missing as "Not listed".

## Live sheets

Some sheets keep themselves up to date. AlwaysBot fetches them itself, on a
timer, and no brain is asked. **+** shows them.

| Sheet | From | Refreshed every |
|---|---|---|
| Weather | [Open-Meteo](https://open-meteo.com/), and official alerts from the [National Weather Service](https://www.weather.gov/) or [Environment Canada](https://weather.gc.ca/) | 15 minutes |
| Issues | GitHub | 5 minutes |
| A tool's answer | An MCP server you added | 5 minutes |
| A log | This computer | 10 seconds |
| Music | Your music player on this computer | 2 seconds |
| Timer, quick controls | This computer | 1 second |
| Copies and downloads | This computer | 2 seconds |
| World clock | This computer | 5 seconds |
| Home | Your Home Assistant | 5 seconds |
| Builds | GitHub | 5 minutes |
| News | The sites you choose | 15 minutes |
| Agents | Claude Code, Codex, Antigravity and Symbiont on this computer | 10 seconds |

They are refreshed only while the canvas is open and the sheet is not rolled
up; small cards are refreshed too. ↻ does it now. The foot of a sheet says where it is from and when it was
read; if a refresh fails, the last answer stays and the sheet says so.

- **Weather** without a place uses the one in your settings. The card has the
  weather now with a line on what is coming, the next 24 hours (point at an
  hour for its details), the next 7 days, sunrise and sunset, wind, UV,
  humidity, visibility, pressure and rain, in your units and clock. The hours
  are the place's own.
  Official warnings, watches, advisories and statements for the place are at
  the top, each with its own sign. Click one to read it on the weather
  service's site. They are read for places in the United States and its
  territories, and in Canada. Anywhere else, or when the service does not
  answer, the card says that alerts are missing, so a card without that line
  and without an alert had none when it was read. It can be 15 minutes
  behind and is refreshed only while the canvas is open: do not rely on it for
  your safety.
  In the United States, **Radar** opens the National Weather Service's radar
  map of the place in your browser.
- **Issues** need no account for a public repository. For a private one, or
  many sheets, save a token with `alwaysbot mcp key GITHUB_TOKEN`. It is sent
  to `api.github.com` and nowhere else.
- **Tools:** only a tool that is turned on, only reads, and that you have not
  told the bot never to use. Name it in a few words, or pick it in **Put
  up…**. One that needs details is put up from a terminal:

```sh
alwaysbot canvas live tool mcp_cve_list_feed --arguments '{"kev": true}' --label "Exploited holes"
alwaysbot canvas live weather "Lisbon"
alwaysbot canvas live issues owner/name
alwaysbot canvas live log ~/build.log
alwaysbot canvas live agents
alwaysbot canvas live music spotify
alwaysbot canvas live builds owner/name
```

The cards below are there too: `timer`, `controls`, `clips`, `clock`, `news`
and `home`.

[Tools](tools.md#programs-on-your-computer-through-mcp) shows how to add a
server, also one on the internet.

## Cards with buttons

- **Timer:** "Focus" runs 25 minutes; type "4 tea" for one of your own. Pause
  it, add 5 minutes or stop it. These are the bot's own timers, so it tells
  you when the time is up, also with the canvas closed, and timers you set in
  the chat show here.
- **Quick controls:** volume, sound, the microphone, Bluetooth and the bot's
  do not disturb. The microphone's switch is for every program, not only for
  AlwaysBot. On Linux it uses PipeWire or PulseAudio, and BlueZ. A Mac has the
  volume and sound only, and Windows only do not disturb for now.
- **Builds:** the newest run of each GitHub workflow and the newest release
  with the kinds of files in it. When the release before had a `.dmg` and this
  one has none, it says so. The token is the one for issues.
- **World clock:** each city's time, its day and its working hours, and when
  everyone is at work, by your clock. A city it does not know is looked up
  once at Open-Meteo.
- **News:** the newest headlines of up to 8 sites, by their RSS or Atom feed.
  A click opens one in your browser. Each site sees that this computer asks
  for its feed; only public `https` addresses are read.
- **Copies and downloads:** the last 10 texts you copied while the card is up,
  and the 8 newest files in Downloads. Drag one out again, or copy or open it.
  Programs are only shown in their folder. Copies stay in memory until you
  close the card, the canvas or the app: they are never saved and never go to
  a brain. What a password manager marks as secret, or what looks like a
  password or a key, is left out; that last one is a guess, so close the card
  when you copy secrets. Copies are Linux only for now, downloads work
  everywhere.
- **Home:** the devices from [Home Assistant](home.md) that you let the bot
  see, by room. Only the ones it may use have buttons. What the bot would ask
  about first, such as unlocking a door, it asks in its chat, and nothing
  happens until you say yes there.

What these cards show is never handed to your brain.

## Music

"Music player" or "what's playing" puts up the song that plays, with its
cover, previous, play/pause and next. It works with whichever player is on:
Spotify, Tidal, VLC, Rhythmbox, a music site in your browser and others. With
several on, buttons at the top pick one; "make me a card that controls
Spotify" names one from the start. It speaks to the player on this computer
the way your media keys do (MPRIS), so it needs no account and no sign-in.
Linux only for now.

**Save to notes** adds the song, its album or its artist to
`AlwaysBot/Music.md` in the first notes folder that AlwaysBot may write to.
In the chat or by voice, say "save this song to my notes", "save this album"
or "save this artist"; the canvas need not be open.

What plays never goes to your brain from here. A cover comes from the address
the player gives, by the rules for [pictures](desktop.md#pictures-in-the-chat);
Spotify's (`i.scdn.co`) loads by itself. The card cannot add a song to a
playlist, search or change the volume: players do not offer the first two this
way.

## Logs and events

A log comes up as a list of events, newest first: the time, where it is from
and what happened, under the day it happened. Errors and warnings have a
colored edge and say so in words. **Problems** shows only those, the box
above finds words, and a click on a long event opens it. The same line many
times in a row is one event with a count.

Right-click an event for **Copy** and **Ask about this**; both also stand under
an event you click open. On the keyboard, **Tab** goes from event to event,
**Ctrl+C** copies the one in focus and **Shift+F10** opens the menu. "Ask about
this" opens the bot's chat with that one event above the message box, and says
where it goes. Nothing is sent until you write your question and send it.

"This computer's log" reads the system journal (Linux with systemd). "Show
~/build.log" reads the end of any log file you can read. "What you did" shows
the bot's own [activity log](activity.md) the same way, and `alwaysbot canvas
put build.log` puts up a log as it is now.

## Other agents

"My agents" lists the coding sessions and agents running on this computer,
with those that wait for you on top and a count of them.

- **Claude Code:** every open session and background session, its folder, and
  whether it is working, idle, done, or waiting for you, such as for a
  permission. It comes from `claude agents --json`; update Claude Code if it
  says it cannot list them.
- **Codex and Antigravity:** neither has a list to ask for, so you turn each
  one on (below). A session shows its folder and when it began, once
  something happens in it. Codex also tells which tool it asks to use; that
  stays on the sheet until the tool has finished, or when you say no to a
  helper, until your next message there. A session counts as working while
  one of its helpers does. Antigravity does not say
  that it waits for a permission: such a session turns "Quiet for 10 min".
  Idle sessions leave the sheet after two hours, unless one is still open in
  that folder. On Linux and a Mac, a session that has said nothing is listed
  too, as "Open": AlwaysBot sees the program running and in which folder, but
  not what it does.
- **Symbiont:** the agents of the runtime AlwaysBot is set up with, also
  outside ones that report to it. One that has asked for your approval shows
  which tool it wants. Symbiont only tells how it runs an agent, so one that
  is answering a request can still read "Ready".

When Codex or Antigravity is here but not watched, the sheet says so and has
a **Watch** button, which does the same as `watch` here:

```sh
alwaysbot agents list                  # which are watched, and what was heard
alwaysbot agents watch codex           # or antigravity
alwaysbot agents unwatch codex
```

`watch` adds a command of AlwaysBot's to the tool's own hooks file
(`~/.codex/hooks.json` or `~/.gemini/config/hooks.json`), behind any hooks of
yours, and `unwatch` takes it out again. A file it cannot read is left alone.
Codex asks you to trust the new hooks the next time it starts and does not
run them before; the sheet tells you while that is still to do. A session that
was open already has to be closed and started again. The command keeps the session's folder, its state and the
name of a tool that asks, in AlwaysBot's folder; not what you or the agent
wrote. Run `unwatch` before you remove AlwaysBot.

The sheet only watches. Answer an agent where it runs: it cannot be told
anything, approved or stopped from here. Sessions on other computers and
in the cloud are not listed.

## Working with cards

- Click a card to select it. Its buttons show while the pointer is on it or it
  is selected, and what you type next is [about it](#change-a-card-in-your-own-words).
- Drag it by its bar, resize it at the corner, and pin it to keep it in
  front. With the keyboard, move to its title and use the arrow keys, with
  Shift to resize, or Enter to change it.
- When a new card finds no free spot, the others move together to make
  room, around the ones you have moved or pinned.
- "Tidy up", or **Tidy** under **⋯**, lays the cards side by side, around the
  pinned ones.
- "Roll this up" makes a card wait as a small scroll at the edge.
- "Bring back the last card", or the same under **⋯**, undoes closing one.
- **Ask about this** opens the bot's chat. The card, with your ticks and
  notes, goes along with the next message you send there.
- **Copy** and **Save** (as a note) take your changes with them.
- A board holds 12 cards. In a narrow window they stack.

### Small cards

When there is no room for every card in full, the ones you have not used for
the longest turn small. A small card shows the one thing to know, such as the
price, the next appointment or which server is down, or the one button to
press. No button is cut off, and what matters stays in sight at any size: a
question that waits for you, "left this computer", "private" and "not
refreshed".

Click a small card to open it; the cards above and below it make room. **–**
on a card, or "make it small", does the opposite, and **Show all small** is
under **⋯**. Cards that turned small by themselves open again when there is
room.

### Change a card in your own words

Select a card and type, or press **✎** on it. Suggestions stand beside it.
Or name the card, in the chat, out loud or on the canvas:

| Say or type | What happens |
|---|---|
| "bigger", "wider", "small", "to the left", "pin it" | Its size and place |
| "make the timer card blue", "calmer colors", "bigger text" | [Its look](#changing-how-it-looks) |
| "show the bitcoin card in euros", "add solana", "as a table" | [What an item shows](canvas-items.md#shape-it) |
| "close the weather card" | It goes, and can be brought back |
| "make all cards small", "tidy up" | All of them |

With no card named or selected, "make it bigger" is about the one you used
last. In the chat and out loud, say "card" with its name, so that "close the
garage" is never about the canvas.

### Since you were here

Open the canvas after some hours and a line in the top bar says what changed:
"Since yesterday, 18:20: Bitcoin fell 3%." The cards it is about have a dot
until you look at them. The canvas compares this on your computer, and of
your calendar, lists and other private things it says only that something
changed.

## Boards

One canvas can hold several boards, such as one for work and one at home.
There is one to begin with. **⋯ › New board** adds another, and from then
on their names stand there.

| Do this | Or say or type |
|---|---|
| Press **⋯**, then **New board**, and give it a name | "new board Work" |
| Click a name, or press Ctrl and its number | "switch to work", "next board" |
| Drag a sheet by its bar onto a name | "move this to personal", "move the weather to work" |
| Click the open board's name to rename or remove it | "rename this board to Home", "remove the work board" |

![Dragging a sheet onto another board's name](images/canvas-boards.png)

- New sheets land on the open board. Say where to put them elsewhere: "the
  weather on my work board", "compare three tents on my personal board". That
  board opens.
- Each board keeps its own sheets, their places and its own look. A new one
  starts with the look of the board you were on.
- Only the open board is kept up to date. Another one catches up when you
  open it. An answer that is still being written goes on where it began.
- A removed board takes its sheets along. "Bring it back" undoes that until
  AlwaysBot quits.
- There is room for 8 boards with 12 sheets each. In a private conversation
  none can be added or renamed, since names are saved.

## Changing how it looks

Say what you want: "darker, with bigger text", "make it cozy", "terminal
style", "make this sheet green". The canvas shows it at once and asks. **Keep
it**, or it changes back by itself after 30 seconds. "Undo" goes back
further, and "reset the look" starts over. **Look** under **⋯** has the same
choices as buttons.

Warnings, permission questions and the microphone's state cannot be hidden
or restyled away, whoever asks.

## From scripts

```sh
alwaysbot canvas put build.md --title "Night build"   # a Markdown file
uptime | alwaysbot canvas put - --title "Server"         # what is piped in
alwaysbot canvas put status.json                      # A2UI messages
alwaysbot canvas check status.json                    # only say if it is fine
alwaysbot canvas put build.md --board Work              # on that board
alwaysbot canvas list
alwaysbot canvas open
```

Putting a sheet with the same title again replaces it. It works whether or
not the desktop app is running. A program can change and remove only sheets
that programs put there, never yours or the bot's.

JSON is a small, closed part of [A2UI](https://a2ui.org/) 1.0: one message,
or one on each line, of `createSurface`, `updateComponents`,
`updateDataModel` and `deleteSurface`. Unknown parts, web addresses to load,
HTML and scripts are refused, and a refused file changes nothing. There are
examples in `crates/alwaysbot-core/src/canvas/fixtures/`.

## What is kept, and what goes where

- Sheets are saved in `canvas.json` in AlwaysBot's folder, readable only by
  you, and are part of a [backup](backup.md).
- To say what is new, `canvas-seen.json` keeps when you last looked and, of
  public things such as prices, the numbers you saw. Of anything else it keeps
  a fingerprint that shows only whether it changed, and of a private
  conversation nothing. "Forget" removes it; it is not in a backup.
- **Your calendar, reminders, watches and the activity log never go to a
  brain.** Those sheets are read on this computer, have no "Ask about this",
  and what they show is not saved in the file.
- **Logs, your agents and what your tools answer stay on this computer too**, by the same
  rules. The one exception is a single log event you pick yourself with "Ask
  about this" and then send; the rest of the log stays here. Of any live
  sheet, only what to fetch is saved, never the contents.
- A weather sheet sends the place to Open-Meteo. For a place in the United
  States or Canada it also sends the coordinates, rounded to about 100 m, to
  that country's weather service (`api.weather.gov` or `api.weather.gc.ca`)
  for alerts, with the name and version of AlwaysBot and its website, and
  nothing about you. As with any site, they see your network address.
- An issues sheet sends the repository's name to GitHub, and a tool gets the
  details you gave it.
- A sheet says who wrote it. If its words went to a cloud service it says
  "left this computer".
- Sheets made in a [private conversation](memory.md#private-conversation)
  are marked, never saved, and gone when it ends.
- [Forgetting](memory.md#what-forgetting-removes) something also takes away
  sheets that mention it, on every board, and a board named after it gets a
  number for a name.

## Not there yet

Sheets cannot approve tools: permission questions stay in the bot's own
chat. The format also takes a few settings the canvas does not draw yet
(`alwaysbot canvas check` names them).
