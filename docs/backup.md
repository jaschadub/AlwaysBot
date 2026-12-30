# Backup and restore

Everything AlwaysBot keeps about you and how you set it up fits in one
file, so moving to a new computer or undoing a mistake is two commands.

```sh
alwaysbot backup                       # ~/AlwaysBot-backup-<date>.zip
alwaysbot backup ~/safe/bot.zip --activity
alwaysbot restore ~/AlwaysBot-backup-2026-12-10.zip
```

In the desktop app, **Back up now** under Settings → Privacy → Backup writes
the same file to your home folder (`AlwaysBot-backup-<date>.zip`, with `-2`,
`-3` and so on when one from today is there) and says where it went. There
is no file picker in the app. **Restore…** explains how to restore from a
terminal: restoring replaces memory and settings that the running app holds
open, so it is done with the app closed.

## What is in it

| Kept | File in AlwaysBot's folder (`~/.config/alwaysbot`) |
|---|---|
| Settings, including which notes folders are connected (not the notes themselves) | `config.toml` |
| Memory: facts, the journal, the conversation | `memory.db` |
| Sheets on the [canvas](canvas.md) and its look | `canvas.json` |
| [Items](canvas-items.md) you made for the canvas | `items/` |
| [Logs and kanban boards](canvas-items.md#quick-log) you made there | `lists/` |
| Reminders waiting | `reminders.json` |
| [Home Assistant's](home.md) address and the devices you picked | `home.json` |
| When the last morning brief came | `brief.json` |
| Standing "always" and "never" answers for tools | `standing-answers.json` |
| Your own characters and those added from the store | `characters/` |
| Your [skills](skills.md) and what each may use, without the files their scripts left | `skills/` |
| The Symbiont project's agent, tools, policies and `symbiont.toml` | `symbiont/` |
| The [activity log](activity.md), only with `--activity` (or the box in the settings) | `activity.jsonl` |
| Secrets, only with `--include-secrets` | `symbiont/.env`, `keys.env` (cloud model, MCP server and Home Assistant keys) |

Inside is a `manifest.json` with the AlwaysBot version, when it was made,
and every file with its size and SHA-256 checksum.

**Secrets stay out by default.** The Symbiont project's `.env` holds the
tokens `symbi up` runs with and any API keys you put there; the backup says
it left them out. `--include-secrets` keeps them, with a warning: anyone
with the file can use them. After restoring without them, run `alwaysbot
symbiont init` to make new tokens. API keys you keep in your shell's
environment are never part of a backup.

Also left out: speech models and voices (download them again), the trained
wake word (`wake.rpw` and its takes in `wake.takes/`, recordings of your
voice; train it again with `alwaysbot wake train`), and your notes, which are your own files.

The file is written readable only by you, and never over an existing file.
It holds your memory: keep it as private as your notes.

## Restoring

`alwaysbot restore FILE` first checks the whole file and changes nothing if
anything is off:

- it must be a zip with AlwaysBot's `manifest.json`, from this version or
  an older one;
- every file must be listed in the manifest, and match its size and
  checksum;
- names must be plain relative paths inside the places a backup writes:
  no `..`, no absolute paths, no links, and nothing outside the list
  above;
- size limits keep a crafted file from filling the disk.

Then it lists what it replaces and what it adds, and what changes about the
programs, addresses, standing answers and policies in use (restore only a
backup you made), and asks (`--yes` skips the
question). Before it writes anything it saves what is there now, secrets and
activity log included, to `backups/before-restore-<date-time>.zip` in
AlwaysBot's folder, and prints how to undo. Each file is written next to its
place and renamed over it, never through a link. Files that are not in the
backup stay as they are.

Quit the desktop app before restoring (tray → Quit) and start it again
afterwards; `restore` says so when it sees the app running.
