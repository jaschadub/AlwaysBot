# Watches

A watch tells you when something new turns up, such as mail from one
person. Say it once:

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

## Listing and stopping

> What are you watching?
>
> Stop watching mail from Dana.

`/watches` lists them, `/watch Dana` starts one and `/watches stop Dana`
ends one.

From the terminal:

```sh
alwaysbot watch list
alwaysbot watch mail Dana [--out-loud] [--every 10]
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
