# Memory and notes

The bot keeps the conversation, facts you tell it and short summaries of past
sessions in a local SQLite file. Nothing leaves your machine except what the
brain you chose sends to its model.

```sh
alwaysbot memory show
alwaysbot memory forget 3
alwaysbot memory wipe --yes
```

You can also just say it: "remember that I take my coffee black", or "forget
what I said about coffee".

<p align="center">
  <img src="images/forget.png" width="420" alt="The robot pet standing on top of a terminal window with its chat open. The user asks Buddy to stop saying &quot;you're the best human I've ever known&quot; every time, Buddy agrees to skip the line, and a note says it forgot that fact">
</p>

When it forgets something, the chat shows what it dropped, as in
"(forgot: remind the user they're the best human I've ever known)".

In any chat (the desktop face, the pet, `alwaysbot face` and `alwaysbot
chat`), type `/clear` to start the conversation fresh: the bot deletes the
conversation so far and will not see it again, while the facts it remembers
and the summaries of earlier sessions stay. Afterwards it knows that it was
cleared, so "was it cleared?" gets a true answer. `/help` lists the commands.
These are handled by AlwaysBot itself and never sent to the brain.

## Your notes as memory (Obsidian and friends)

Connect any folder of Markdown files: an Obsidian vault, a Logseq graph, a
file-based wiki, or plain notes.

```sh
alwaysbot notes add ~/Notes            # the bot may look things up there
alwaysbot notes add ~/Notes --write    # ...and keep its own memory there too
alwaysbot notes search sourdough starter
alwaysbot notes list
```

Before each reply the bot searches the connected folders for notes that match
what you said and gives the brain up to three short excerpts. The brain is
also told every time that it can read your notes, how many there are and the
titles of the five most recently changed ones, so "can you see my notes?"
gets a truthful answer even when no note matches. It reads `.md`,
`.markdown` and `.txt` files and skips hidden folders such as `.obsidian`.

A face, pet or chat that is already running picks up a newly connected folder
with your next message. `alwaysbot notes list` and `alwaysbot doctor` say
whether each folder can be read and how many notes it holds.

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
