# Watches

A watch tells you when something new turns up, such as mail from one
person, or when an event on your calendar is about to start. Say it once:

> Alert me when a new email arrives from Dana.

The bot looks Dana up in your address book and your mail, on this
computer, and asks before it saves anything:

> Watch for mail from Dana Smith <dana@example.com>? Say yes to save it.

If the name fits more than one person it lists them and you say the
number; if it finds nobody it asks for the address. You can also give the
address straight away.

When mail from Dana arrives, the bot carries an envelope marked "Mail from
Dana". Opening it shows the subject. Add "out loud" ("alert me out loud
when...") and the bot also says "New mail from Dana", but only the sender,
never the subject, and never during do-not-disturb, a call, while muted or
in text-only chat.

## What it needs

A mail program with an MCP server on this computer, with its search tool
turned on. With Mailspring:

```sh
alwaysbot mcp enable mailspring search_mail   # needed
alwaysbot mcp enable mailspring count_mail    # finds people by name in your mail
alwaysbot mcp enable mailspring get_thread    # a slower way to find them
```

See "Programs on your computer, through MCP" in [Tools](tools.md) for
adding the server. People are also found in vCard address books kept as
files (khard, vdirsyncer and similar, under `~/.contacts`,
`~/.local/share/contacts`, `~/.local/share/khard` or
`~/.local/share/vdirsyncer`).

## How it works

- **No model is asked.** Every few minutes (5 by default) the desktop app
  calls the search tool directly with a fixed search: messages received
  from that address since the day before you set the watch. It compares
  the answer with what it saw last time. The first look only learns what
  is already there.
- **Only tools that read.** A tool marked as one that may send, change or
  delete things is refused, whatever asks for it.
- **Nothing leaves this computer, and nothing goes to a brain.** Subjects
  are shown when you open the envelope and are not saved in memory, the
  journal or the activity log. The log notes that a watch was set, stopped,
  or found something, with the watch's name.
- Mailspring searches its own copy of your mail, so an alert comes once
  Mailspring has synced the message, plus up to the watch's minutes.
- If a look fails (Mailspring closed, the tool turned off), the chat says
  so once, and the watch keeps trying.

## A device, a server or a site

> Monitor 192.168.0.1.

The bot pings it every five minutes from then on and carries an envelope when
it goes down and another when it comes back. No brain is asked, and it goes on
until you say "stop watching 192.168.0.1", as long as AlwaysBot runs.

| Say | What happens |
|---|---|
| "monitor 192.168.0.1", "keep an eye on nas.local" | A ping, for a device on your network |
| "monitor example.com" | Opens the site |
| "monitor nas:22" | Tries that port |
| "ping it every 10 minutes" | "It" is the address you wrote last; from one minute to a day |
| "tell me when 192.168.0.1 goes down" | The same, in other words |
| "monitor 192.168.0.1 on the canvas" | Also puts up a card with its light |

With the canvas open the card comes by itself. Taking the card off does not end
the watch. Something that does not answer is asked once more a few seconds
later before you hear that it is down. A device that ignores pings still counts
as up when one of a few usual ports answers or refuses.

Your brain cannot do any of this: it only works while it answers. If it says
that it is checking something every five minutes and no watch is there, a line
under the reply tells you so.

## Before calendar events

> Alert me 10 minutes before my meetings.

The bot then tells you before each event on your calendar: an envelope
marked "Starts in 10 minutes" with the event's time, and its title and
place when you open it. Say a different lead ("half an hour before", "5
minutes before", up to two hours); 10 minutes is the default. All-day
events are left out. Add "out loud" and it also says "Standup starts in 10
minutes", title included this time, but never during do-not-disturb, a
call, while muted or in text-only chat.

It reads the same calendar as the [morning brief](brief.md): .ics files, a
private link, or a calendar tool. Set it up there (Settings, Bot tab,
Morning brief); the brief itself can stay off. For Google Calendar and
other online calendars, see [Private calendar
links](brief.md#private-calendar-links) for where to find the link. The calendar is read every
10 minutes, and each alert comes on time from what was read. A private
link is fetched from its server each time, so that server sees a request
every 10 minutes. Only one calendar watch is kept; ask again with another
lead after stopping it ("stop watching my meetings").

## A number passing a limit

> Tell me when bitcoin drops below 80,000.

The bot looks at the price every 5 minutes, at Kraken's public prices, and
brings an envelope once it is below. Say "above" or "over" for the other
direction, and a currency if it is not dollars. It tells you once. It tells
you again only after the number was clearly back on the other side, and not
more than once an hour. If the number is past the limit already, you hear so
within a minute.

Any number on an [item of the canvas](canvas-items.md#be-told-about-a-limit)
can be watched too. Its source is read as often as its kind allows, also
while the canvas is closed. Prices are for information, and can be a few
minutes old: do not rely on them for trading.

## Listing and stopping

> What are you watching?
>
> Stop watching mail from Dana.

`/watches` lists them, `/watch Dana` starts one, `/watch calendar` warns
before events and `/watches stop Dana` ends one.

From the terminal:

```sh
alwaysbot watch list
alwaysbot watch mail Dana [--out-loud] [--every 10]
alwaysbot watch calendar [--before 15] [--out-loud]
alwaysbot watch remove 1          # a number from the list, a name, or all
alwaysbot watch check             # look once now and print what each sees
```

## Any other tool

Any turned-on tool that only reads can be watched; you are told when its
answer has something new (a new entry in a list, or a changed text):

```sh
alwaysbot watch tool mcp_mealie_list_recipes --label "new recipes" --every 60
alwaysbot watch tool mcp_ms_search_mail --label "unread invoices" \
    --arguments '{"query": "subject:invoice is:unread"}'
```

Watches are looked at only while the desktop app runs. They are kept in
`watches.json` in AlwaysBot's folder, and backups include them.
