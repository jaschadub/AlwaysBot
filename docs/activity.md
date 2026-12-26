# Activity log

AlwaysBot keeps a short record of what it did on your behalf, so you can
check it at any time: what it searched or read, which tool ran, which file
you handed it, which reminder it set, what went to a brain that is not on
this computer, and which permission allowed each of those.

Open it from Settings (Privacy tab, **What I did…**), from the 🛡 button next to the
settings button in the chat of the face or the pet, or just ask: "what have
you done today?" or "show activity", typed or said. That question is
answered by AlwaysBot itself, never sent to a brain. `/activity` (or `/log`)
does the same.

From a terminal:

```sh
alwaysbot activity            # the newest 50 entries
alwaysbot activity --today    # only today
alwaysbot activity --all      # everything kept
alwaysbot activity --clear    # delete the log (asks first; --yes to skip)
```

Each entry shows the time, what happened, a short target, where the data
went (this computer, my server or cloud, with anything that left this
computer in amber) and which permission allowed it:

```
14:02  Tool        ran weather (api.open-meteo.com) · cloud · symbiont · the “open” permission preset
14:05  Permission  allowed set_light (192.168.1.20) · my server · standing answer: always
14:09  Sent        sent your message with its context · cloud · claude-code · your setting: brain = claude-code
```

## What is recorded

| Kind | When |
|---|---|
| Tool | a Symbiont tool ran, a coding agent used (or was refused) one of its own tools such as web search, or a coding agent you connected [showed a card, a line or a question](agent-calls.md) (its name; never the text or your answer) |
| Permission | a tool call that asks first was allowed or turned down: by you once, by a standing "always" or "never", by no answer, or by the `locked` preset |
| Sent | a message went to a brain whose place is "my server" or "cloud"; whether it carried your context or just the question |
| Read | matching notes from a connected notes folder were added to a message (their titles) |
| File | you dropped a file, text or link on the bot (its name) |
| Reminder | a reminder, alarm or timer was set, by you or because the brain asked for one |
| Memory | something remembered about you was changed or deleted |
| Backup | a backup was made or restored |
| Clipboard | the clipboard was read after you allowed it, and what was read went to a brain (how many characters; never the text) |
| Screen | a screenshot of the region you picked was taken, and it, or the words read from it, went to a brain (its size; never the picture or the words) |
| Notifications | notifications were read out, or shared with a brain to answer your question (how many, from which programs; never their titles or texts). A notification merely arriving is not recorded. |
| Setup | an update you asked for was downloaded and checked (the file's name), or `alwaysbot doctor --fix` made a repair (what it changed) |
| Brief | the [morning brief](brief.md) was put together: which parts were read (calendar, weather, reminders, mail), never what they said; each calendar or mail tool it called on this computer (its name); and the place sent to Open-Meteo for the weather (labeled cloud) |

The permissions read like this:

| Words | Meaning |
|---|---|
| the “open”, “ask” or “locked” permission preset | the Symbiont policy you picked ([Permissions](permissions.md)) |
| you allowed once / you said no | your answer on the ask-first card, typed, spoken or `alwaysbot approvals` |
| standing answer: always / never | an earlier "always" or "never" for that tool |
| no answer, which counts as no | nobody answered in time |
| the coding agent's own permissions | Claude Code, Codex, Cursor or opencode acting under its own settings, which AlwaysBot does not set |
| no permission needed (local) | nothing left this computer |
| you asked for it | you dropped the file, asked for the reminder, asked about your notifications or asked for the download yourself |
| your setting: … | a choice in your settings, such as the brain or a connected notes folder |

## What is not recorded

Entries are kept short: a few words and a short target such as a tool's
name, a file's name or a note's title. Never what you said, the brain's
reply, a tool's arguments or a file's contents.

In a [private conversation](memory.md#private-conversation) only the kind of
thing is kept ("something (private conversation, details not kept)"), not
what or which. When you ask the bot to forget something, entries that
mention it lose their words too ([Memory](memory.md#what-forgetting-removes)).

The log is `activity.jsonl` in AlwaysBot's folder (`~/.config/alwaysbot`),
readable only by you. When it reaches 256 KB it moves to `activity.1.jsonl`,
replacing the one before, and a new log starts, so it never takes more than
about half a megabyte. It never leaves your computer. **Clear the log…** in
the window or `alwaysbot activity --clear` deletes both files.

What happens inside a brain is that brain's business: Symbiont journals
every tool call in its own audit journal, and a coding agent keeps its own
logs. This log is AlwaysBot's account, in plain words, of what it did and
why it was allowed.

## For developers

Any code can add an entry with one call; see the comment at the top of
`crates/alwaysbot-core/src/activity.rs`, which also says how to add a kind.

```rust
use alwaysbot_core::activity::{self, AllowedBy, Entry, Kind};

activity::record(
    &paths,
    Entry::new(Kind::Clipboard, "read the clipboard")
        .allowed_by(AllowedBy::YouOnce)
        .reach(Reach::ThisComputer),
);
```
