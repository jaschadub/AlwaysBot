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

Every step of it comes with 0.4.0-rc.4. What is left is trying it end
to end on more real desktops, and the rest of the list below.

## New in 0.4.0-rc.4

These come with 0.4.0-rc.4, on top of 0.4.0-rc.3 below.

- **The canvas.** A window where answers stay as sheets you can tick off,
  sort, move and come back to, with live weather, charts, music, logs,
  timers and what your coding agents are doing, on boards such as work and
  personal. You can also describe an item of your own and shape it. It is
  off until you open it ([The canvas](canvas.md)).
- **Skills.** Give the bot skills in the `SKILL.md` format, for local models
  through Symbiont and for Claude Code. Linux only for now
  ([Skills](skills.md)).
- **Long jobs that report back**, also those Claude Code starts
  ([Long jobs](skills.md#long-jobs)).
- **Pictures in the chat** ([The face](desktop.md#pictures-in-the-chat)).
- **Hyprland 0.57.** Start at login and pinned sheets work with
  `hyprland.lua`, and the guide has the Lua window rules and key binds
  ([Wayland and Hyprland](wayland.md)).
- **An easier first install.** The install script takes the AppImage on
  read-only systems such as Bazzite, and `alwaysbot doctor` no longer calls
  a new install a problem.
- A phone call next to the computer no longer keeps the bot answering, and
  an open chat hides with the pet under a full-screen window.
- Models that Ollama runs in its own cloud are labeled as the cloud.
- The character store tries again when GitHub is busy, and says so plainly
  when it still fails.
- The weather uses the state or country of a place, and date and time cards
  show the right day and time. An answer that is on a card is no longer
  written a second time as text.

## New in 0.4.0-rc.3

These come with 0.4.0-rc.3, on top of 0.4.0-rc.2 below.

**Installing**

- **Windows in every release.** A [Windows 11 installer](install.md#windows),
  and **Download and verify** for it in Settings.
- **Updates with your system.** A package source for apt, dnf, zypper and
  pacman ([Install](install.md#updates-with-your-system)).
- **All of the setup in the app.** Settings downloads Piper with its voice
  and sets up Symbiont, and the welcome window offers your own server.

**Connections**

- **Home Assistant.** See and switch the devices you pick, also without a
  model, and a pet that reacts to the house ([Home Assistant](home.md)).
- **Proton Drive.** Find, read and save files through Proton's own program
  ([Proton Drive](tools.md#proton-drive)).
- **A browser for pages that need one.** Opt-in, sandboxed and only for
  reading ([Tools](tools.md#a-browser-for-pages-that-need-one)).
- **Calls from coding agents.** Claude Code, Codex and others can have the
  pet show a card, say a line or ask you something and wait for the answer,
  off until you turn it on ([Calls from coding agents](agent-calls.md)).

**Voice and answers**

- **An answer begun while you talk.** With a model on this computer or
  your own server, the bot loads it when it starts listening and begins an
  answer at each short pause. It is used only if you say nothing more
  ([Starting on the answer early](voice.md#starting-on-the-answer-early)).
- **Sound that comes back.** After sleep, a restarted sound server or a
  headset plugged in or out, the bot opens the microphone and speakers again
  by itself ([Voice](voice.md#sleep-and-headsets)).
- The wake word is heard again while music plays, and more talk that
  [isn't for the bot](voice.md#talk-that-isnt-for-the-bot) is left alone.
- The time and the date come straight from the clock, with any brain.

**Chat, reminders and memory**

- More [chat commands](desktop.md#chat-commands): `/retry`, `/copy`,
  `/stop`, `/remember`, `/search`, `/name`, `/brain`, `/doctor` and
  `/version`. They are the same in every chat, `/quit` included, and
  `alwaysbot chat` completes them with Tab.
- **Reminders in the terminal.** `alwaysbot chat` and the terminal face
  set, list, cancel and ring them, shared with the desktop app
  ([In the terminal](desktop.md#in-the-terminal)).
- What you ask it to remember is saved even when a small model forgets to
  say so, and the window with what it did and knows is easier to read.
- A notification shows once in the chat, and a click closes its card.

**The pet**

- **The pet comes first.** A new install starts as the pet wherever the
  desktop can show it, and the face is a simple window you can pick instead.
  Existing setups start as they did
  ([Pet mode](pet-mode.md#turning-it-on-and-off)).
- **Lighter when idle.** The face and the pet rest between blinks and tail
  flicks instead of drawing all day. Share of one CPU core, drawn without a
  graphics card: the face 17% before and 3% now, a sitting pet 22% and 4%, a
  floating one (the Orb) 19% and 7%, a pet roaming about 27% and 17%, hidden
  to the tray 0.7% as before.
- **Music and films.** Characters sway to music between dances and bring
  popcorn to a film, each in its own way (`media.toml`); the face joins in,
  and a full-screen window with sound counts as a film
  ([Pet mode](pet-mode.md#music-and-video)).
- Two new big stunts: a helicopter backpack and a shower of ones and zeros.

## New in 0.4.0-rc.2

These came with 0.4.0-rc.2, on top of 0.4.0-rc.1 below.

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

- An experimental build for Windows 11, made by CI but not part of that
  release ([Windows notes](windows.md)).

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
  ([Pet mode](pet-mode.md#turning-it-on-and-off)), and fixes that keep the chat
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

### Doing things in the browser

The bot can open a page in a [sandboxed browser](tools.md#a-browser-for-pages-that-need-one),
opt-in and only to read it. Some jobs mean clicking and typing on a site
instead. That would come later and one step at a time: small local models are
unreliable at it, page text can try to steer the bot, and every step that
sends something would ask first. It would still never use your own browser
or the sites you are signed in to. Mac and Windows wait for a sandbox as
strict as the one on Linux.

### Home Assistant and other local services

Built, not yet tried with a real Home Assistant ([Home
Assistant](home.md)): its MCP server through `alwaysbot mcp add
--home-network`, the bot's own home tools with the devices you pick, simple
commands without a model, and a pet that shivers, hears the doorbell and
brings word of the laundry. Still open: signing in through the browser
(OAuth) instead of a token, and other local services in the same shape,
such as Frigate cameras or Jellyfin.

### Proton Drive and Proton Mail

[Proton Drive](tools.md#proton-drive) is built: the bot lists, finds, reads
and downloads files, and asks every time before it uploads or shares. It
has not been tried with a real Proton account yet. Files others shared with
you, and searching inside files, may follow.

Proton Mail already works for the morning brief through
[Proton Mail Bridge](https://proton.me/mail/bridge) (paid plans), which
serves your mail as IMAP on this computer: set the brief's IMAP server to
`127.0.0.1:1143` with the user name and password that Bridge shows
([Calendar and mail](brief.md#calendar-and-mail)). Not yet tried with a
real Proton account. Mail in chat follows the plan for local mail apps
(Thunderbird, Mailspring) through `alwaysbot mcp`.

### Always on, lightly

Idle CPU is down and the microphone and speakers recover on their own
(see "New in 0.4.0-rc.3" above). Still to come: trying a real suspend and
resume, and a real headset plugged in and out, on more computers; and a
lighter walk, which is what costs the most now.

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

### A folder on the canvas

Proposed, not built. A sheet on [the canvas](canvas.md) that keeps a set of
things together, such as "Taxes" or "Trip to Japan", so that you can ask
about them and come back later.

- **Drop things in:** files, links, copied text or another sheet. You see
  everything in it and can take anything out.
- **Ask the folder:** type a question on it, and the bot answers from what
  is in it and says which file it used.
- **Only when you ask:** its contents stay out of your other chats, and
  nothing is sent to the brain before you ask. The folder says whether that
  brain runs on this computer or in the cloud.
- **Your files stay put:** it points to the originals, so edits show up, and
  taking one out never deletes it.

The hard part is size: a small local model cannot read a pile of files at
once, so the parts that matter have to be found first. Documents and text
come first, pictures later.

### Also planned

- Apps signed with an Apple Developer ID and a Windows certificate, so
  macOS and Windows open them without a warning.
- Coding agents run as Symbiont managed agents, inside the sandbox.
- MCP servers called through Symbiont itself rather than AlwaysBot's
  bridge, once Symbiont can reach servers on a local address and run a
  trusted local server outside its container.
- Pet mode: more tricks and moves, checked on more desktops, and the
  chosen character in the face's window too, not only when roaming.
- Voice polish: in-process speech output.
- Votes for the store's Popular order: the sorting is built, and counting
  starts once each character has its vote issue.
- Windows and macOS: more use on real PCs and Macs ([Windows notes](windows.md),
  [Mac notes](macos.md)).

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
