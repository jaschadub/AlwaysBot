# Roadmap

These are plans, not promises: the order may change, and some ideas may
change shape once they meet real desktops. Ideas and reports are welcome as
[issues](https://github.com/jaschadub/AlwaysBot/issues).

## The goal for the next release

One everyday workflow, start to finish, on a fresh Ubuntu install with
Hyprland:

1. Open AlwaysBot from the app launcher and pick a local model that is
   already installed.
2. Press a key and ask "What did I write about the backup plan?". It answers
   from your notes, with a link to the note it used.
3. Say "Remind me to test it Friday", close the face, and get the reminder
   on Friday.

That shows why you would install AlwaysBot, trust it with your notes and
leave it running.

## Jobs that work without a model

Small, reliable things worth summoning the bot for every day, answered by
AlwaysBot itself even when no model is running (as "flip a coin" already
is):

- Timers and reminders ("remind me in 20 minutes") that survive a restart
  and respect do-not-disturb and quiet hours.
- "Save this as a note", into a connected notes folder.
- "Mute until 3" and similar, by voice or text (today do-not-disturb for a
  set time is `alwaysbot dnd on --minutes`).

## Your own server

A "Use my server" setup for a home GPU, as easy as a cloud account: test the
connection, list the models, remember the choice. The microphone, speech
recognition, memory and notes index stay on the laptop; only the question
and the note excerpts you allow go to the server. When the server is away,
say so ("Home GPU unavailable") and offer a smaller installed model instead.

## Ask my notes

- An incremental local search index (SQLite FTS5) instead of reading the
  folders on every request, so large vaults stay fast.
- Answers that point at the note and heading they came from, as links you
  can open.
- "Ask about selected text" as a desktop shortcut.

## Look things up on the web

Proposed, not started. A model only knows what it was trained on, so
questions about recent events, versions or prices get stale answers, and
today a link you paste cannot be opened or summarized. The plan is a small
set of web tools that stay off until you set them up.

**One `search` tool, with a choice of provider.** The bot calls it only when
a question needs fresh facts, not on every message. Providers it could use:

- **A coding agent you already have** (Claude Code, Codex or Cursor), using
  its own web search. No extra setup if one is installed, but it is slower,
  uses your subscription, and the question goes to that agent's cloud.
  It is started with only its web tools allowed, so it cannot run commands
  or edit files, and only the question is sent, never your memory or notes.
- **SearXNG**, a search engine you host yourself. No key and no account;
  it needs one container running, which `alwaysbot symbiont up` could
  start.
- **Ollama web search**, convenient if you already run Ollama. It needs an
  Ollama account key, and queries go to Ollama's cloud.
- **Brave Search API**, with its own index. It needs a key.
- **Tavily**, a search service made for AI tools. It needs a key.

DuckDuckGo is left out: it has no official search API, and scraping its
pages breaks often and goes against its terms.

**A page reader**, so the bot can open a link you give it, or a result it
found, and read or summarize the text. Today every web tool is limited to
one fixed address, and no tool may take an address as input, so the
reader needs its own rules: for example only pages you pasted or that the
search returned, never private or local addresses, text only, and a size
limit.

How they would be kept safe:

- Each runs as a Symbiont tool allowed to reach only the provider you chose.
- A lookup is labelled as leaving this computer, like answers from a cloud
  brain ([Run it locally](local.md)).
- Text from web pages is treated as material to read, never as
  instructions to the bot.

Open questions: whether to build it now, which provider is tried first
(the coding agent when one is installed, or SearXNG), and whether `alwaysbot
symbiont up` should start SearXNG by itself.

**Later: a browser, opt-in.** Some pages need JavaScript, and some jobs mean
doing things on a site rather than reading it. For those, a headless
browser could run inside the sandbox with its own empty profile, read-only
at first, and asking first before each use. It is not the default
because it is slow, small local models are unreliable at driving it, and
page text can try to steer the bot. It would never use your own browser
or the sites you are signed in to. Even with a browser, the bot still needs
search to find pages.

The split into a search tool and a separate page reader, and reducing a
fetched page to its readable text, follow the approach
[OpenClaw](https://docs.openclaw.ai/tools/web-fetch) takes. Only the
approach is borrowed, not code (OpenClaw is TypeScript, AlwaysBot is Rust),
and permissions stay tighter: each tool is a Symbiont tool tied to the one
provider you chose.

## Calendar and mail

Proposed, not started. A later, opt-in ability to answer "what's on my
calendar tomorrow?" or "any mail from the landlord?" for a Google account,
through [gog](https://github.com/openclaw/gogcli), an open source (MIT)
command line tool for Gmail, Calendar, Drive and other Google services.
gog already has pieces that fit: a read-only mode, an allowlist of exact
commands, a switch that blocks sending mail, and sign-in tokens kept in
the system keyring.

- It would run as a Symbiont tool, off until you connect an account.
- Reading comes first. Anything that sends, changes or deletes (an email,
  an event, a file) always asks first.
- Mail and calendar text is treated as material to read, never as
  instructions to the bot.

Open questions: which actions count as read-only and which need approval
every time; how gog's sign-in stays out of the model's reach (the tool
runs gog, the model only sees its answers); and whether to start with
calendar alone, since mail is the riskier half.

## Always on, lightly

Idle behaviour treated as a release feature:

- Start at login, as an opt-in.
- Tested across suspend and resume, and when a headset is plugged in or
  out.
- Idle CPU measured and brought down for the pet, the face and a tray-only
  mode. Today, drawn without a graphics card, the face takes about a fifth
  of a CPU core and the pet about a third.
- Pet mode checked on Hyprland itself (so far it has been tried on Sway and
  X11).

## Also planned

- Packages in a package repository, so updates come by themselves.
- Pet mode: more tricks and moves, and checked on more desktops. The
  chosen character in the face's window too, not only when roaming.
- Voice polish: a download helper for models, in-process
  speech output.
- Coding agents run as Symbiont managed agents, inside the sandbox.
- Asking first from the terminal face and `alwaysbot chat`, not only the
  desktop face.
- macOS and Windows, later.
