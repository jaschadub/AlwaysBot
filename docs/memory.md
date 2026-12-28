# Memory and notes

The bot keeps the conversation, facts you tell it and a journal of what is
worth keeping from past sessions in a local SQLite file. Nothing leaves your machine except what the
brain you chose sends to its model.

```sh
alwaysbot memory show                  # what is saved, where it came from, where copies are
alwaysbot memory edit 3 takes coffee with oat milk
alwaysbot memory forget 3 --dry-run    # every copy forgetting fact 3 would remove
alwaysbot memory forget 3
alwaysbot memory pin 3                 # send fact 3 with every message
alwaysbot memory search boiler         # search earlier conversations
alwaysbot memory tidy --dry-run        # what a tidy-up would take out
alwaysbot memory tidied                # tidy-up suggestions and what went, to put back
alwaysbot memory restore t2
alwaysbot memory private on            # same as /private in a chat
alwaysbot memory wipe --yes
```

You can also just say it: "remember that I take my coffee black", or "forget
what I said about coffee". The brain does the saving, and small local models
sometimes say they will remember and then do not. When that happens,
AlwaysBot saves it from your own words: what you asked it to remember, what
you said to call you, or what the bot just promised to remember. Every save
shows as "remembered: …" in the chat, and `alwaysbot memory show` lists what is
saved. The rules for this read English only.

<p align="center">
  <img src="images/forget.png" width="420" alt="The robot pet standing on top of a terminal window with its chat open. The user asks Buddy to stop saying &quot;you're the best human I've ever known&quot; every time, Buddy agrees to skip the line, and a note says it forgot that fact">
</p>

In any chat (the desktop face, the pet, `alwaysbot face` and `alwaysbot
chat`), type `/clear` to start the conversation fresh: the bot deletes the
conversation so far and will not see it again, while the facts it remembers
and the journal of earlier sessions stays. Afterwards it knows that it was
cleared, so "was it cleared?" gets a true answer. `/help` lists the commands, and typing `/` shows them
([Chat commands](desktop.md#chat-commands)).
These are handled by AlwaysBot itself and never sent to the brain.

## What I know about you

Ask "what do you know about me?" (typed or said), type `/known`, use
**What I know about you…** in Settings (Privacy tab), or the 🛡 button in the chat, and a
window lists everything AlwaysBot keeps about you, with where each item came
from. AlwaysBot answers that question itself; no brain is asked.

| Kept | Where it came from |
|---|---|
| Remembered facts | something you typed, something you said out loud, a conversation (from `alwaysbot face`, which mixes both), the journal, or a file you handed over (by its name); with the words you said when that message is still saved, and when it was saved |
| Journal entries | lessons, open items, topics and what was learned, each with the day of the conversation it was written after |
| Standing answers | the "always" or "never" you gave a tool on the ask-first card, and when |
| Where you are | the location set in the settings, which goes with every message |

Each kind is a section you can fold, with a count; the chips at the top jump
to a section and **Find** narrows the list. Older summaries and things a
tidy-up took out start folded. Each item shows where it came from and the
day in one short line; point at that line for the whole story. Where a
section's items also live in your notes is said once, under the section. A
line the journal learned that is also a remembered fact is shown once, as the
fact; deleting it takes it out of the journal too. Lessons that no longer
reach the brain (old ones saying it cannot see the clock or has no access to
something) are marked "no longer used".

Things saved by versions that did not keep sources yet say "before sources
were kept".

Remembered facts also have **Pin** or **Unpin** (see
[Which facts go with each message](#which-facts-go-with-each-message)), and
things a tidy-up took out are listed last with **Put back**.

Each item has **Edit** and **Delete**. Changing a fact also changes its
line in your notes' `AlwaysBot/Memory.md`; changing a journal entry keeps its
label (a lesson stays a lesson) and changes its line in
`AlwaysBot/Journal/`. A standing answer switches between always and never.
**Delete** removes every copy: for a fact that is everything listed under
[What forgetting removes](#what-forgetting-removes); for a journal entry the
entry and its line in your notes; for a standing answer the answer, so the
tool asks again. Changes and deletions are noted in the
[activity log](activity.md) by number only, never with their words.

From a terminal, `alwaysbot memory show` lists the same with numbers:
`12` for a fact, `j7` for a journal entry, `a:weather` for a standing
answer, `location`. Then:

```sh
alwaysbot memory edit 12 has two dogs
alwaysbot memory edit j7 Say when unsure instead of guessing.
alwaysbot memory edit a:weather never
alwaysbot memory forget j7
alwaysbot memory forget a:weather       # asked again next time
alwaysbot memory forget location
```

To keep all of it in one file, or move it to another computer, see
[Backup and restore](backup.md).

## Which facts go with each message

While the bot remembers no more than 50 facts (`[memory] max_facts`), all of
them go with every message. Past that, every message carries:

- **pinned facts**: those you pinned, and core facts such as your name, how
  to address you, your birthday, allergies or language, unless you unpinned
  them;
- **the ten newest facts**;
- **facts that match what you just said**, up to eight, looked up by its
  words on this computer.

So an old fact never silently drops out: it comes back when you talk about
it. Pin or unpin a fact with **Pin** in "What I know about you" or
`alwaysbot memory pin 12` / `unpin 12`. Pinned facts show a "pinned" mark.

## Earlier conversations

The saved conversation has a search index (SQLite full-text, in the same
file). When a message reaches back, as in "what did I tell you last week
about the boiler?", "do you remember…" or "you said…", the bot gets the
three best matching exchanges older than the recent history, each with its
day, together with that message only. `alwaysbot memory search <words>` shows
what it would find.

Private conversations are never in the index, and messages you made it
forget, cleared with `/clear` or erased with `wipe` leave it with them.

## Tidying memory

About once a day, after you have been away from the computer for 15
minutes, the desktop app lets the brain look over a batch of what it
remembers (up to 30 facts at a time, the next batch each day, so a small
local model's context holds the whole list). The brain only proposes;
AlwaysBot checks each proposal and finds:

- **repeats**: the same fact saved twice (exact repeats are found across
  all facts without asking the brain). One fact counts as a repeat of
  another only when it says nothing the other does not, so "plays chess"
  is never a repeat of "plays guitar", and two facts can never both go as
  repeats of each other;
- **facts your own words do not back up**: only when the whole message the
  fact was learned from is still saved, shown together with what the bot
  had said just before, so a fact learned from a "yes" is judged with the
  question it answered;
- **facts a newer one replaced**, such as an old city after a move;
- **lessons** in the journal that repeat another or are too vague to help.

By default nothing goes on its own. What a tidy-up finds waits at the top
of "What I know about you" under **Tidy-up suggestions**, each with **Take
out** and **Keep**, and the chat names it (or says how many when there
are several). A fact you keep
is never suggested again. Turn off **Ask me before anything is taken out**
(under Privacy) or set `tidy_ask = false` to let tidy-ups take things out
themselves.

Facts you changed, pinned, kept or set in the settings are never touched.
One tidy-up takes out at most 5 facts and 3 lessons; if the brain proposes
more, nothing changes at all. If you change, pin or forget a fact while
the brain is still thinking, your change wins. The tidy-up also stops as
soon as you are back, so your own message never waits behind it.

What goes is listed under **Tidied away** for 30 days with **Put back**;
a fact put back returns to your notes' `Memory.md` if it was there, and
no tidy-up suggests it again. From a terminal: `alwaysbot memory tidied`
lists suggestions and what went, `alwaysbot memory accept t3` (or `all`)
takes a suggestion out, and `alwaysbot memory restore t3` keeps a
suggested fact or puts back a tidied one. Forgetting something also
deletes its suggestions and kept copies.

A tidy-up sends your remembered facts and the words they came from to the
brain, so by default it runs only when the brain is on this computer or
your own server, and never through a fallback in the cloud. The setting is
**Tidy my memory while I am away** under Privacy, or in the configuration:

```toml
[memory]
tidy = "local"    # "always" allows a cloud brain too, "off" only by hand
tidy_ask = true   # suggest only; false lets tidy-ups take things out
```

`alwaysbot memory tidy` runs one now (`--dry-run` only shows what it would
find). With a small local model, expect it to find less; it errs on the
side of keeping things.

## The journal

When a conversation ends (you close the chat, the face or the pet), the bot
writes down what is worth keeping from it, not a retelling. Each line has a
label:

| Label | What it holds | What happens with it |
|---|---|---|
| `Lesson:` | something that went wrong and what to do next time, such as a guess given as fact or a reminder that never came | the five newest go with every message, so the bot acts on them |
| `Open:` | something not finished: a reminder asked for, a promise, an unanswered question | goes with every message for two weeks, or until a later conversation marks it `Done:` |
| `Done:` | an open item that was finished or dropped | closes it |
| `Learned:` | a lasting fact you told it about yourself, or a preference; never a guess from what you asked about (a line saying you like or are interested in something is dropped unless you said so yourself) | also saved as a remembered fact |
| `Topic:` | a subject you work on or want to come back to | the three newest go with every message |

Greetings, small talk and quick questions such as the time are left out, so a
conversation with nothing worth keeping leaves nothing. For example:

```
- Lesson: When nothing I have can check it live, say so plainly instead of guessing.
- Open: Remind the user to call the plumber on 2026-03-14 at 9 AM.
- Topic: The user is reading the guide of a networking library and wants a short summary of each chapter.
```

`alwaysbot memory show` lists every entry, and with a writable notes folder
they also go to `AlwaysBot/Journal/`. Plain summaries written by older
versions stay and count as recent conversations. The brain you chose writes
these lines, so a small local model may miss a lesson now and then.

## What forgetting removes

Forgetting a fact takes it out of every place AlwaysBot saved it, not just
the list of facts:

- the fact itself;
- the saved conversation: the message it was learned from, the bot's answer,
  and any other saved message that mentions it. Their words are replaced
  with "(removed: the user asked me to forget this)", so the bot sees that
  something was taken out but not what. When you ask out loud, your request
  to forget, which repeats the thing, goes too;
- the sentences of journal entries that mention it (an entry with
  nothing left is deleted);
- with a writable notes folder, its line in `AlwaysBot/Memory.md` and the
  journal sentences in `AlwaysBot/Journal/` that mention it;
- sheets on the [canvas](canvas.md) and [items](canvas-items.md) you kept
  that mention it, whole;
- the words of [activity log](activity.md) entries that mention it (the
  entry stays, as "something you asked me to forget").

"Mentions" is decided by the fact's own words (minus filler such as "user" or
"likes"), so it may take out a little more than the fact, never on purpose
less. When you ask out loud for something that was never saved as a fact, it
still removes the messages and summaries about it.

Afterwards the chat says what really went, as in "(forgot “takes coffee
black”; also removed it from 3 saved messages and 1 summary)", or "(nothing
saved matched “sourdough”, so there was nothing to forget)". That note comes
from AlwaysBot, not from the model, so it is true whatever the model said.
`alwaysbot memory forget <number>` prints the same list, and `--dry-run`
shows it without removing anything.

What AlwaysBot cannot reach: your own notes outside its `AlwaysBot` folder,
a notes folder it may only read, and anything the brain keeps on its own. A
model on a server, Symbiont's logs, and coding agents such as Claude Code or
Codex can keep their own records of what was sent to them, and AlwaysBot
cannot erase those.

## Private conversation

Type `/private` in any chat (or use the tray menu, or `alwaysbot memory
private on`) and nothing new is saved: no conversation log, no facts, no
summaries, nothing in your notes. The bot still knows what was saved before,
follows the private conversation while it lasts (kept only in the running
program's memory), and says so if asked. A fact it would have remembered is
shown as "(not saved: this conversation is private)". Type `/private` again
to end it; what was said in it is dropped. It stays on across restarts until
you end it. The brain you chose still receives each message, so private here
means "not kept by AlwaysBot", not "not sent".

## Your notes as memory (Obsidian and friends)

Connect any folder of Markdown files: an Obsidian vault, a Logseq graph, a
file-based wiki, or plain notes.

```sh
alwaysbot notes add ~/Notes            # the bot may look things up there
alwaysbot notes add ~/Notes --write    # ...and keep its own memory there too
alwaysbot notes search sourdough starter
alwaysbot notes list
alwaysbot notes reindex                # build the search index again from scratch
```

Before each reply the bot searches the connected folders for notes that match
what you said and gives the brain up to three short excerpts. The brain is
also told every time that it can read your notes, how many there are and the
titles of the five most recently changed ones, so "can you see my notes?"
gets a truthful answer even when no note matches. It reads `.md`,
`.markdown` and `.txt` files and skips hidden folders such as `.obsidian`.

A face, pet or chat that is already running picks up a newly connected folder
with your next message. `alwaysbot notes list` and `alwaysbot doctor` say
whether each folder can be read, how many notes it holds and how many of
them are in the search index.

### The search index

The notes are searched through an index (SQLite full-text search) in
AlwaysBot's own folder (`notes-index.db` next to `memory.db`), never inside
a vault. Before each reply the folders are still walked, but only notes whose
time of change or size differ from last time are read again; new notes are
added and deleted ones dropped. The first question after connecting a big
vault takes as long as reading it once; later ones read only what changed.
The index follows the same rules as before: hidden folders, the `AlwaysBot`
folder, symlinks and files over 1 MB are left out, at most 5,000 notes per
folder.

The index holds a copy of your notes' text. Delete the file whenever you
like; it is built again on the next question. `alwaysbot notes reindex`
reads every note again and drops folders that are no longer connected. If
the index cannot be opened, the bot reads the folders directly, as it did
before there was one. A word matches the start of longer words (`starter`
finds `starters`), but not the middle of one.

### Which note an answer came from

Each excerpt handed to the brain carries the nearest heading above the
matching text and a short id (`N1`, `N2`, …), and the brain is asked to cite
the ones it used with a tag like `[cite: N1]`. AlwaysBot, not the model,
turns the cited excerpts into source lines under the answer, such as
"Note: Sourdough › Feeding", which are shown in the chat and never spoken.
Each one is a link that opens the note: in Obsidian (`obsidian://open`) when
the folder is an Obsidian vault (it has an `.obsidian` folder), otherwise the
file itself with your usual program. In the desktop chat only links to notes
inside your connected folders open; anything else stays plain text. When the
model cites nothing, a note whose title the answer names is listed instead;
when it names none either, no source line is shown. Small local models often
forget to cite.

With the Symbiont brain, `notes add` (and `symbiont init`) also lets
Symbiont's read-only file tools (`list_files`, `grep_files`, `read_file`)
see the folders, under `/workspace/notes/<folder name>`, through
`[sandbox.roots] source_roots` in `symbiont.toml`. Entries you add there
yourself are kept. Restart `symbi up` after connecting or removing a folder.

With `--write`, the bot mirrors what it remembers into an `AlwaysBot` folder
inside the vault: facts in `AlwaysBot/Memory.md` and one journal file per day
in `AlwaysBot/Journal/`. They are ordinary notes you can read and link to.
The bot never changes any other file in the vault. It does not read edits you
make in that folder back into its memory yet; use `alwaysbot memory` or just
tell it.

The search is by keywords, not meaning, and note text reaches whichever brain
you use, so connect only folders you are happy to share with that model.
