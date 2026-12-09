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

- Reminders ("remind me in 20 minutes to stretch", "remind me Friday at
  4pm to send the report") are understood without a model, survive a
  restart and arrive as envelopes the pet carries. Still to come: repeating
  reminders, timers with a countdown, and holding the tap until a
  full-screen window is gone.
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

A model only knows what it was trained on, so questions about recent
events, versions or prices get stale answers.

**Built: a coding agent as the brain looks things up itself.** When Claude
Code, Codex or Cursor is the main brain, it acts with the permissions you
gave it, so it searches the web whenever its own settings allow, and the
bot is told to search before answering anything that may have changed.
`alwaysbot doctor` says whether web search is allowed and what to add if
not. See [What a coding agent may do](brains.md#what-a-coding-agent-may-do).

**Still proposed, for the other brains** (`direct` and `symbiont`): a small
set of web tools that stay off until you set them up. Today a link you
paste into those cannot be opened or summarized.

**One `search` tool, with a choice of provider.** The bot calls it only when
a question needs fresh facts, not on every message. Providers it could use:

- **A coding agent you already have** (Claude Code, Codex or Cursor), used
  as a search helper behind a local brain. No extra setup if one is
  installed, but it is slower, uses your subscription, and the question
  goes to that agent's cloud. Unlike a coding agent as the main brain, it
  would be started with only its web tools allowed, so it cannot run
  commands or edit files, and only the question is sent, never your memory
  or notes.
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
- A lookup is labeled as leaving this computer, like answers from a cloud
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

## Programs on your computer, through MCP

Proposed, not started. Many programs now offer an
[MCP](https://modelcontextprotocol.io/) server, for example a mail app that
runs on your computer. AlwaysBot could use the ones you list, so "any mail
from the landlord?" is answered by your own mail app instead of a cloud
account.

- Only servers you add, and at first only ones on this computer (started
  by AlwaysBot, or listening on a local address).
- Each server and each of its tools is off until you turn it on.
- Calls go through Symbiont, so its policy and asking first apply to every
  tool, the same as web tools today. Tools that send, change or delete ask
  every time.
- A tool's description and its results are treated as material to read,
  never as instructions to the bot.
- Each server is labeled like a brain: this computer, my server, or cloud.

**What Symbiont already has.** Symbiont 3.0 can call tools on MCP servers:
each tool is a manifest in `tools/` with an `[mcp]` block, the servers are
listed in `mcp-config.toml`, and calls pass its policy check like any other
tool. What stands in the way of a local mail app today:

- It speaks to servers over stdio only; servers on a local address
  (HTTP) are planned there but not built.
- It starts each server inside a container, which cannot reach a program
  running on your desktop or its files unless they are handed over one
  by one.
- It refuses any tool whose description is not signed with SchemaPin, and
  most servers are not signed. Turning that off is meant for development
  only.
- Every tool needs its own manifest; AlwaysBot would have to write them
  from what the server offers and show you each one before it is used.

So this needs work in Symbiont too (a local-address transport, a way to
run a trusted local server outside the container, and a deliberate,
per-server choice to accept unsigned tools), or a small bridge on the
AlwaysBot side that Symbiont calls.

**Without Symbiont.** The direct brain has no tools at all, and AlwaysBot
keeps it that way: tools exist only where Symbiont keeps them in bounds.
Coding agent brains have MCP support of their own, configured in the agent,
outside AlwaysBot's control.

**How it fits the other plans.** MCP is a way in, not a feature: a search
service or a calendar that offers an MCP server could be used this way,
but web search keeps its own small, fixed tool so it works with no extra
setup, and calendar and mail through gog stay a separate option for a
Google account. Whichever route is used, the same rules apply.

Open questions: whether to start with stdio servers only; whether
unsigned local servers may be allowed, and how that choice is shown; and
whether the server list lives in AlwaysBot's settings or Symbiont's
`mcp-config.toml`.

## Bring your own agent

Proposed, not started. Someone who already runs a personal agent such as
[OpenClaw](https://docs.openclaw.ai/) or
[Hermes Agent](https://hermesagent.com/) could pick it as AlwaysBot's
brain. AlwaysBot becomes the face and voice; the agent answers, with its
own search, browser, mail and MCP tools. For those users it covers much of
the web, calendar and MCP plans above at once. It is optional and never
the default.

**Likely no new brain type.** Both agents can serve an OpenAI-style
chat endpoint on this computer, which the `direct` brain already speaks:
OpenClaw from its gateway (off until you turn it on, an agent picked by
the `model` name) and Hermes Agent from its API server (off until you
turn it on, key required). The first step is to check that the `direct`
brain covers them as they are, then add a preset for each with the right
address, key setting and model name, and a check in `alwaysbot doctor`.
Running the agent as a command, like the coding agents, is the fallback.

**Its own permissions, not AlwaysBot's.** These agents run tools with the
permissions you gave them, outside Symbiont, so AlwaysBot's policy and
asking first do not apply. The brain picker, `alwaysbot doctor` and the
label on each answer must say so plainly, as they do for coding agents.
An agent on this computer can still send your words to a cloud model or a
web service, so it is labeled by where it may send them, not by the
address AlwaysBot talks to.

**Memory and personality overlap.** Both agents keep their own memory and
persona. Two ways to settle it, to be chosen:

- Send AlwaysBot's character prompt and the question, and let the agent
  own memory. AlwaysBot's saved facts and notes are not sent.
- Send only the question, as a cloud fallback does, and keep the bot's
  voice and personality on AlwaysBot's side.

Open questions: which of the two, whether AlwaysBot's own memory stays on
alongside the agent's, and whether a "bring your own agent" preset list
should also cover other agents with the same kind of endpoint.

## Notice video and music

Proposed, not started. AlwaysBot could notice when you are watching a
video or listening to music and behave to match, with options you set and
moves each character can have.

**How it would know.** On Linux, players announce what they are doing
over MPRIS on the session bus: playing or paused, and the title and
artist. Sound streams that are playing show up in PipeWire, the same way
the call auto-mute already sees programs using the microphone. Telling
video from music is less certain: a player that names its content helps,
and so does a full-screen window while sound plays, but a browser tab can
be either. On macOS, "now playing" is not open to apps, so it may only
know that something is playing.

**What you could set**, separately for video and for music:

- Stay quiet: no spoken replies, chimes or idle tricks while a video
  plays, so it does not talk over a film.
- Listen harder for the wake word while music plays, so lyrics do not
  wake it.
- Keep the pet off a full-screen video (it walks to the edge or sits
  in a corner).
- Let the pet join in: nod or dance along to music, sit and watch a video.
- Mention what is playing, or never mention it.

**What a character could bring.** Packs stay data only, so a character
would add, for example:

- its own pose for "watching" and "listening", such as headphones or a
  bowl of popcorn as extra parts that show only then;
- how it moves to music (nodding, swaying, tapping a foot), picked from the
  moves AlwaysBot draws for every character;
- whether it is the type to watch along or to wander off.

A character that defines nothing gets plain defaults from its body's parts,
as moods do today.

**Privacy.** Only what the system already shows every program is read:
that something plays, which program, and the title the player announces.
No audio is recorded or analyzed. Titles stay on this computer and reach
the brain only if you turn "mention what is playing" on.

Open questions: whether video and music should be one switch or two at
first; whether titles are read at all or only "something is playing";
which player and browser cases count as video; and whether stay quiet
during video should be on by default.

## Always on, lightly

Idle behavior treated as a release feature:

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
- Sorting the character store by popularity. The store's list can already
  be sorted by newest or by name; popularity needs a source of numbers that
  respects privacy, and AlwaysBot will not count or report what you add.
  Open question: a hand-picked "featured" order, or signals GitHub already
  has (stars or reactions on each character), or something else.

## Touch commands

Talking to the pet with your hands instead of words, using the mouse
gestures it already feels:

| Gesture | Meaning |
| --- | --- |
| Stroke it (move the pointer back and forth over it) | It purrs or glows: a calm, wordless "I'm here". Nothing is sent anywhere. |
| Poke it (a quick click on the body) | "What's up?": it shows the newest envelope or card, or says what it is doing. |
| Shake it (carry it and wiggle) | Stop: cuts off speech and the reply on its way, like the stop button. |
| Flick it away (throw it toward a screen edge) | "Not now": it hides at that edge until called, with do-not-disturb on. |
| Tuck it into a corner | Do-not-disturb until it is pulled out again; it curls up and sleeps there. |
| Throw something at it | Same as handing it a file or text: it catches it and offers what it can do. |

Each gesture needs a clear, forgiving threshold so that ordinary carrying
never turns into a command, a short visible reaction so you know it was
understood, and a way to turn gestures off. Pointer input on Hyprland and
other Wayland desktops needs testing before this is built.

