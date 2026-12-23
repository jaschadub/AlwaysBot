# Roadmap

These are plans, not promises: the order may change, and some ideas may
change shape once they meet real desktops. Ideas and reports are welcome as
[issues](https://github.com/jaschadub/AlwaysBot/issues).

## The everyday workflow

One everyday workflow, start to finish, on a fresh Ubuntu install with
Hyprland:

1. Open AlwaysBot from the app launcher and pick a local model that is
   already installed.
2. Press a key and ask "What did I write about the backup plan?". It answers
   from your notes, with a link to the note it used.
3. Say "Remind me to test it Friday", close the face, and get the reminder
   on Friday.

Every step of it comes with 0.4.0-rc.2. What is left is trying it end
to end on more real desktops, and the rest of the list below.

## New in 0.4.0-rc.2

These come with 0.4.0-rc.2, on top of 0.4.0-rc.1 below.

**Asking first and staying safe**

- The question before a tool runs shows the whole call, a yes has to be a
  clear one, and a spoken "always" allows only that call
  ([Permissions](permissions.md)).
- An "always" ends when the tool changes, and a program's tool asks unless
  it clearly only looks things up ([Tools](tools.md)).
- Restoring a backup says first what it changes about what AlwaysBot may
  run or reach ([Backup](backup.md)).

**Everyday jobs**

- [Watches](watches.md): "alert me when mail arrives from Dana" and
  "remind me 10 minutes before my meetings".
- "What's my next meeting?" answered in chat from
  [your calendar](brief.md#asking-about-your-calendar), and step-by-step
  help for finding a calendar's private link.
- "Next song" and "pause the music" by voice or typing, with any brain.
- Web searches when you ask for the web, and a button on the Info Sheet
  that opens the page an answer came from.

**Memory**

- Facts [looked up by what you say](memory.md#which-facts-go-with-each-message),
  with the ones you pin always there, a search of
  [earlier conversations](memory.md#earlier-conversations), and
  [tidy-ups](memory.md#tidying-memory) that ask before they change
  anything.

**Voice**

- A more reliable wake word that follows a renamed bot, and **Try the wake
  word** in Settings.
- Talk that [isn't for the bot](voice.md#talk-that-isnt-for-the-bot) is
  left alone, and made-up words stay out of the chat.
- The bot says when its voice stops working and brings it back by itself.

**Brains**

- [opencode](brains.md#opencode) as a coding agent, and
  [one Claude Code conversation](brains.md#keeping-one-claude-code-conversation)
  you can resume.
- Symbiont 3.0.1, with a key of AlwaysBot's own
  ([Symbiont](brains.md#symbiont)).

**The pet and the chat**

- Characters can bring props and little scenes, and pick the look of the
  Info Sheet ([Characters](pet-mode.md#characters)).
- The time under every chat line, and one
  [time format](configuration.md#time-format) everywhere.
- The pet shows at start on Wayland, and start at login works on Hyprland
  and Sway.

**Windows**

- An experimental build for Windows 11, made by CI but not part of
  releases yet ([Windows notes](windows.md)).

## New in 0.4.0-rc.1

These came with 0.4.0-rc.1, on top of 0.4.0-beta.3 below.

**Installing**

- A one-line [install script](install.md#install-script) that picks the
  right package, checks it, and offers the optional parts.
- An [Arch Linux package](install.md#arch-linux), built on Arch, and
  `alwaysbot launcher on` to put a tarball or source build in the app menu.

**Voice**

- A new wake word engine: it listens for the name only while someone
  speaks, picks its own threshold from your teaching takes, and checks the
  name with speech recognition before waking. The first word after the
  wake word is kept ([How the wake word works](voice.md#how-the-wake-word-works)).
- The system's own voice (`say` on a Mac, `espeak-ng` on Linux) when no
  speech server or Piper can speak, so the bot talks out of the box.

**The brief and answers**

- Calendar and mail for the [morning brief](brief.md#calendar-and-mail)
  without an MCP server: calendar files, a private iCal link, a Maildir,
  notmuch or IMAP, read only.
- Answers in your [measurement units](configuration.md#measurement-units).

**Chat and the face**

- Nine more [chat commands](desktop.md#chat-commands), such as `/dnd`,
  `/remind`, `/character` and `/brief`.
- A message box that grows to several lines, and colored code with a Copy
  button on the Info Sheet.
- On stock GNOME, a **Restart as a pet** button on the face
  ([Pet mode](pet-mode.md#turning-it-on)), and fixes that keep the chat
  on screen there.

**Mac**

- Hints no longer point at Symbiont on a Mac, MCP tools for the brief work
  without it, and macOS asks for the microphone
  ([Mac notes](macos.md)).

## New in 0.4.0-beta.3

These came with 0.4.0-beta.3, the first release with the Mac app built
from main.

**Everyday jobs**

- Reminders that repeat ("every weekday at 8"), timers with a countdown,
  and reminders that wait while a full-screen window is up
  ([Pet mode](pet-mode.md)).
- "Take a note: ...", "save this as a note" and "mute until 3", understood
  without a model in the desktop app, and "take a note" and "mute until 3"
  in the terminal too ([Pet mode](pet-mode.md)).
- A [morning brief](brief.md), off until you turn it on.
- Web search and a page reader for the `symbiont` brain, with SearXNG,
  Brave, Tavily, Ollama web search or Claude Code as the provider
  ([Looking things up on the web](tools.md#looking-things-up-on-the-web)).
- Now playing in the pet's chat, with previous, play/pause and next, and
  the music paused while you talk to the bot
  ([Music and video](voice.md#music-and-video)).
- A local search index for your notes, answers that link the note they
  came from, and "ask about selected text"
  ([Memory and notes](memory.md#the-search-index),
  [Ask about selected text](desktop.md#ask-about-selected-text)).

**Brains and connections**

- A first-start window that sets up any brain: a local model, an OpenAI,
  Anthropic or OpenRouter API key, or a coding agent, with a note on
  privacy and cost for each ([First start](install.md#first-start)).
- [Your own server](brains.md#your-own-server) for a home GPU, and
  [a personal agent](brains.md#a-personal-agent) (OpenClaw or Hermes Agent)
  as the brain.
- Programs on this computer through their MCP servers, each server and
  tool off until you turn it on
  ([Programs on your computer, through MCP](tools.md#programs-on-your-computer-through-mcp)).

**Trust**

- An [activity log](activity.md) of what the bot did, and
  ["What I know about you"](memory.md#what-i-know-about-you) to see and
  edit what it remembers.
- [Backup and restore](backup.md), with secrets left out unless you ask.
- Help with what you copied, questions about your screen and noticing
  notifications, each asking first or off until turned on
  ([Clipboard, screen and notifications](context.md)).
- A once-a-day check for a new release, which never installs anything
  ([Updates](install.md#updates)), and
  [`alwaysbot doctor --fix`](troubleshooting.md#let-doctor-fix-what-it-can).
- Asking first from the terminal face and `alwaysbot chat`, not only the
  desktop face.
- AlwaysBot's folder and files readable only by you, and every build
  naming its commit and build date (`alwaysbot --version`, `alwaysbot
  doctor`).

**Voice and the face**

- After an answer it keeps listening for a moment, so you can answer back
  without the wake word ([Voice](voice.md#answering-back-without-the-wake-word)).
- Hearing a voice before you pick it, and a
  [second language](voice.md#a-second-language).
- A resizable face window ([The face](desktop.md)), and start at login
  ([Start at login](desktop.md#start-at-login)).
- Voice set up from the app: Settings, under Voice, downloads speech
  recognition and a Piper voice and teaches the wake word, and the
  desktop app starts Symbiont by itself ([Voice](voice.md#setting-up)).
- Headphones while the microphone is off and a sleep mask during
  do-not-disturb, on the tray icon, the face and every character
  ([The face](desktop.md)).

**The pet**

- Big stunts when the desktop is idle: a cannon, a zip line, a balloon
  ride, a helicopter backpack, a shower of ones and zeros, a flag on the top step and a rare visitor.
- Dizzy when shaken, a knock on the glass, sweating in bouts while the
  computer works hard, and a puff of smoke as it comes and goes.
- [Touch commands](pet-mode.md#touch-commands), a pet mode switch in the
  settings, and a choice of [monitor and workspace](pet-mode.md#monitors-and-workspaces).
  Moving between desktops and workspaces stays seamless, with no
  animation on the way.
- Characters announce their own moves in their own words, and the pet's
  chat folds away while a stunt carries it across the screen.
- Refreshed built-in characters and more in the
  [character store](https://characters.alwaysbot.org/), which can sort by
  popularity.

## Still planned

### Jobs that work without a model, everywhere

Notes and "mute until 3" work without a model in the desktop app and the
terminal. Still to come: reminders in `alwaysbot chat` and the terminal
face, which today say they cannot set one there.

### More chat commands

Planned, not built:

- `/brain` (or `/model`): say who is answering and switch brain or model
  from the chat.
- `/doctor`: run the checks and show what is missing, short enough for a
  chat bubble.
- The same commands in every chat: `/quit` listed in `/help` and the "/"
  list, "/" completion in `alwaysbot chat`, and a character's own moves for
  `/move` in the face as well as the pet.
- `/retry` to answer the last message again, `/copy` for the last answer,
  `/stop` to cut off a spoken reply, `/remember` to save a fact, `/search`
  to look something up on the web, `/name` to rename the bot and `/version`.

### The rest of the setup in the app

Still done from a terminal: installing the `piper` program and
`alwaysbot symbiont init`. The first-start window does not offer your own
server yet either.

### A browser, opt-in

Web search and the page reader are built for the `symbiont` brain. Some
pages need JavaScript, though, and some jobs mean doing things on a site
rather than reading it. For those, a headless browser could run inside the sandbox with its own empty profile, read-only
at first, and asking first before each use. It is not the default
because it is slow, small local models are unreliable at driving it, and
page text can try to steer the bot. It would never use your own browser
or the sites you are signed in to. Even with a browser, the bot still needs
search to find pages.

### Home Assistant and other local services

Proposed, not built. "Turn off the office lights" or "is the garage door
shut?" is exactly what an always-on buddy should handle, and
[Home Assistant](https://www.home-assistant.io/) runs on your own network,
open source, like AlwaysBot. The plan, in steps:

1. **Through Home Assistant's own MCP server.** Home Assistant (since
   2025.2) has a [Model Context Protocol Server](https://www.home-assistant.io/integrations/mcp_server/)
   integration. Its "Device control" tool set reaches only the entities
   you already expose to voice assistants, at `/api/mcp/assist`, and it
   has a read-only option. AlwaysBot's local MCP bridge (`alwaysbot mcp
   add`) can talk to it once the bridge accepts servers on your home
   network (today it takes this computer only) and sends Home Assistant's
   sign-in (OAuth, or a long-lived access token). A setup page would ask
   for the address, test it and list the tools to turn on.
2. **A `home` tool on Home Assistant's local API**, with a long-lived
   access token kept out of the model's reach. You pick the rooms and
   devices the bot may see and touch; anything that unlocks or opens
   (locks, garage doors, alarms) asks every time.
3. **Simple commands without a model**, like reminders today: "lights
   off", "set the heat to 68", answered at once, also when no model runs.
4. **The pet reacts to the house**: it shivers when the room is cold,
   perks up at the doorbell, and brings an envelope when the laundry is
   done.

The Symbiont sandbox reaches a device on your network only when allowed
by its exact address (`private_origin = true` in an outbound
capability, as `alwaysbot tools add-api --local` writes today), so each
step stays tied to the one Home Assistant you name. The same shape could
later cover other local services, such as Frigate cameras or Jellyfin.

### Proton Drive and Proton Mail

Proposed, not built. Proton offers an official
[Proton Drive command line tool](https://proton.me/support/drive-cli)
for Linux, Mac and Windows. You sign in once through your browser
(`proton-drive auth login`), and it can list, upload, download and share
files, with `--json` output for scripts. It does not sync or mount a
folder. The plan:

1. **A `drive` tool wrapping that program**, run as a Symbiont tool.
   Listing and downloading work by default; uploading and sharing ask
   first every time. The bot never sees your Proton sign-in, only the
   program's output.
2. **File contents stay local.** What the bot reads from Drive goes only
   to a brain on this computer, unless you allow your own server or the
   cloud for it, as with `cloud_fallback` today.
3. **A simpler start that needs no new code:** copy a Drive folder to
   disk on a timer (a systemd timer running `proton-drive filesystem
   download`) and point the notes vault at it, so "what did I write
   about the move?" searches it like any other note.

Proton Mail already works for the morning brief through
[Proton Mail Bridge](https://proton.me/mail/bridge) (paid plans), which
serves your mail as IMAP on this computer: set the brief's IMAP server to
`127.0.0.1:1143` with the user name and password that Bridge shows
([Calendar and mail](brief.md#calendar-and-mail)). Not yet tried with a
real Proton account. Mail in chat follows the plan for local mail apps
(Thunderbird, Mailspring) through `alwaysbot mcp`.

### Music and video, further

The pet already dances to music and settles down for a video
([Music and video](voice.md#music-and-video)). Still to come:

- What a character brings: its own "watching" and "listening" looks, such
  as headphones or a bowl of popcorn as extra parts that show only then,
  and its own way of moving to music (nodding, swaying, tapping a foot),
  or being the type to wander off during a film.
- The face window joining in (today only the pet reacts).
- A full-screen window plus sound as a sign of video, for players that say
  nothing.

### Always on, lightly

- Tested across suspend and resume, and when a headset is plugged in or
  out.
- Idle CPU measured and brought down for the pet, the face and a tray-only
  mode. Today, drawn without a graphics card, the face takes about a fifth
  of a CPU core and the pet about a third.

### Quicker answers and surer judgment

Proposed, not built.

- **A small "decider" model for yes-or-no calls.** A second, small and
  fast model (a small local Ollama model would do) answers the quick
  questions that today fall to the main brain or to fixed rules: is this
  speech meant for me, is this action risky, is the job done. Asking it
  whether a line was really said to the bot should cut down on phantom
  speech and false wake words, without waking the main brain for every
  sound.
- **A countdown as a middle level of ask-first.** Between "always ask"
  and "just do it": a risky action shows a small pill with Cancel and Now,
  and runs on its own after a few seconds unless you cancel. Actions that
  always ask today (anything that sends, deletes or unlocks) would keep
  asking.
- **Starting while you are still talking.** The brain begins on the
  partial sentence as speech comes in, and checks its start against the
  full sentence once you stop, so the answer arrives sooner. If you change
  course mid-sentence, the early start is thrown away.
- **AlwaysBot as an MCP server.** Claude Code, Codex and other coding
  agents could call AlwaysBot to have the pet show a card, say a line out
  loud or ask you something and wait for the answer. Every call goes
  through the same permission check as the bot's own tools, and the
  server listens on this computer only.

### Also planned

- Packages in a package repository, so updates come by themselves.
- Coding agents run as Symbiont managed agents, inside the sandbox.
- MCP servers called through Symbiont itself rather than AlwaysBot's
  bridge, once Symbiont can reach servers on a local address and run a
  trusted local server outside its container.
- Pet mode: more tricks and moves, checked on more desktops, and the
  chosen character in the face's window too, not only when roaming.
- Voice polish: in-process speech output.
- Votes for the store's Popular order: the sorting is built, and counting
  starts once each character has its vote issue.
- Windows: an experimental, unsigned Windows 11 x64 build is in main and
  built by CI on every push ([Windows notes](windows.md)); next are trying
  it on real PCs and adding it to releases. macOS has an experimental,
  unsigned build with every release ([Mac notes](macos.md)).

## On hold

### Calendar and mail

Google's Workspace AI Tools Addendum requires, from
February 1, 2027, that tools driven by an AI model reach Workspace data
through Google's own MCP servers or its command line tool, and gog's
maintainers say gog cannot be maintained under those rules. So gog is not
used. The morning brief reads calendar files, a private iCal link, a
Maildir, notmuch or IMAP by itself ([Calendar and mail](brief.md#calendar-and-mail)),
and a calendar or mail app on this computer that offers an MCP server
can be used through `alwaysbot mcp`
([Programs on your computer, through MCP](tools.md#programs-on-your-computer-through-mcp)).
The plan as it was first written: a later, opt-in ability to answer "what's on my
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
