# Skills

A skill is a folder with a `SKILL.md`: instructions for one job, often with
scripts that do it. Claude Code, Codex and others use the same format. Give
your bot one and it can use it with a local model through
[Symbiont](brains.md), or with Claude Code as its brain.

Skills run on Linux for now, and need kernel 6.7 or newer.

## Adding one

The [Discogs toolkit](https://github.com/jaschadub/discogs-toolkit), for the
records you own, as the example:

```sh
alwaysbot skills add jaschadub/discogs-toolkit
```

`skills add` takes a repository on GitHub, a folder, or the name of a skill
Claude Code or Codex on this computer already has, also one from a Claude
Code plugin. It shows what the skill would get (web sites, folders, keys and
the commands that run without asking) and adds it once you agree. The bot
gets its own copy, so a later change to the original reaches it only through
`alwaysbot skills update <name>`.

For a local model, make `symbiont` the brain and restart Symbiont once
after the first skill. With Claude Code there is nothing more to do.

| Command | What it does |
|---|---|
| `alwaysbot skills list` | The bot's skills, what each may use, and those your coding agents have |
| `alwaysbot skills allow <name> --site api.example.com` | Let a skill reach more: also `--read`, `--folder`, `--key` and `--without-asking` |
| `alwaysbot skills run <name> <command>` | Run one of its commands yourself, in the same sandbox, such as signing in |
| `alwaysbot skills update <name>` | Get the newest version |
| `alwaysbot skills remove <name>` | Take it away again |

What a skill may use is in `skills/<name>/skill.toml` in AlwaysBot's folder.

## What a skill can reach

A skill's scripts run in a sandbox of their own:

- They read the skill's files and the folders you gave it, and write only to
  the folders you said and a work folder of its own. The rest of your home
  folder is closed to them.
- They reach only the web sites you gave it, through AlwaysBot.
- They see none of your environment, only the keys you named.

Commands you listed as only looking things up run at once. Every other
command asks you first, every time, and shows the whole command. That is
decided by AlwaysBot, not by the model. The `locked`
[permissions](permissions.md) turn every command down, and `ask` asks for
the lookups too. In a chat where nobody could answer, such as a script, a
command that needs a yes is turned down at once.

This holds for skills you gave the bot. Claude Code as the brain also has
its own skills and plugins, which follow Claude Code's settings instead
([What a coding agent may do](brains.md#what-a-coding-agent-may-do)).

## Long jobs

A command gets 50 seconds. One that needs longer goes on in the background:
the bot says that it runs, and tells you when it is done or has failed. It
goes on while you talk about other things, change the brain or restart
AlwaysBot, for up to three hours. A restart of the computer ends it, and the
bot says so the next time it starts.

While do-not-disturb or a call is on, or the bot is muted, the news waits in
an envelope.

This needs the desktop app, since something has to be there to tell you. In
the terminal, use `alwaysbot skills run`.

What a job printed stays in `jobs/` in AlwaysBot's folder for a day after you
heard about it, or until `/clear`.
