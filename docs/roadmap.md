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

