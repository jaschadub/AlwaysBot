# Pet mode

This is how a new install starts: the bot roams your screen with a small
body. It walks along the bottom of the screen and the tops of windows,
climbs, falls off ledges, rides along when you move its window, naps, and
keeps out of sight while something is full screen, a screen saver included.
An open chat goes with it and comes back as you left it. Click the pet to
talk; drag it to carry it.
Voice works just as with the window.

<p align="center">
  <img src="images/pet-dance.gif" width="720" alt="The robot, Ferris the crab and the black kitten doing their dance with music notes">
</p>

Left alone, it pulls stunts of its own: a zip line, a cannon, a balloon
ride, a helicopter backpack and a rope swing.

<p align="center">
  <img src="images/desktop-pet.gif" width="960" alt="A desktop with a terminal and a browser showing the AlwaysBot GitHub page. Left alone, the robot pet rides a zip line and fires itself out of a cannon, then vanishes; Ferris the crab floats up on a balloon and drifts down under a parachute, then rides a zip line; Gopher swings on a rope">
</p>
<p align="center">
  <img src="images/ferris-time.png" width="286" alt="Ferris the crab standing on the edge of a terminal window on a real desktop, with a speech bubble saying &quot;It is 9:50 AM right now.&quot;">
</p>

## Turning it on and off

A new install starts as the pet wherever the desktop can show it. If you
used AlwaysBot before, an update keeps what you had. The other choice is the
[simple window](desktop.md): just the face, staying where you put it. To have
the pet itself stay put, [set it down in a bottom corner](#touch-commands)
and it sleeps there.

Switch with any of these:

- The welcome window, on the first start
- The paw button (🐾) in the row under the face, which shows when the
  pointer is over the face. Where the desktop cannot show the pet, the face
  stays and its chat opens with the reason; on GNOME it also offers
  **Restart as a pet**.
- The tray menu: **Switch to the pet** or **Switch to the simple window**
- Settings, **Pet** tab, under **On your desktop**
- `/pet` in the chat
- The window button in the pet's chat
- `alwaysbot-desktop --toggle-pet`, for example from a key bind

The choice is remembered for the next start.

## Talking to it

Click the pet and its chat opens above it (below it near the top of the
screen). The pet holds still while the chat is open or while it listens or
answers. Drag the handle on the chat's edge to make it taller; double-click
the handle for the usual size.

The chat stays open until you close it. To have it close by itself, set
**Hide the chat after** on the Pet tab to 1 to 30 minutes. The minutes count
from the last thing that happened in it: a message, a key, a click or the
pointer moving over it. It never closes while the bot is answering, listening
or waiting for your answer, or while you have something typed and not sent.
Click the pet to open it again, with the same conversation.

What it shows while you talk:

| You see | Meaning |
|---|---|
| Sound arcs by its face, a hand to its ear | It is listening |
| Gestures, moving mouth | It is speaking |
| Three bouncing dots, a tap on its chin | It is working on an answer |
| A card over its head | A short answer: the weather, a time, a date, a coin flip, a notification. Click it to close it; the chat keeps it. |
| The **Info Sheet**, a page unrolling beside it | A long answer, formatted, with code in colors and a Copy button on each code block. It opens as tall as the answer needs; drag its corner to resize it. Pin it in front 📌 (see [Wayland](wayland.md) for what pinning does there), copy it, or save it to your notes; ✕ or Esc rolls it up. Turn it off with "Info Sheet for long answers" in Settings (`info_sheet = false`). |
| A card with a key: **Yes, once**, **Always**, **No**, **Never** | A tool wants to run and asks first ([Permissions](permissions.md)). The pet stays put until you answer. |
| An envelope | A reminder, or a reply you have not seen yet. Click it, or press the talk key, to open it. |
| Headphones | The microphone is off |
| A sleep mask | Do-not-disturb is on |

<p align="center">
  <img src="images/pet-gear.png" width="760" alt="Characters plain, with headphones while the microphone is off, with a sleep mask during do-not-disturb (over the eyes asleep, pushed up while walking), and with both">
</p>

## Hand it things

Drag a file, selected text or a link onto the pet (or the face window). It
catches it and offers **Summarize**, **Save to notes** (into
`AlwaysBot/Inbox/` in your notes folder) and, for short text or a link,
**Remember it**. With voice on it asks "Shall I summarize it?" and listens
for a yes or no. You can also just ask a question about what it holds. ✕
or Esc puts it down.

Nothing goes to the brain until you pick what to do with it.

| It takes | Limit |
|---|---|
| Text files of any kind (`.md`, `.txt`, code, `.csv`, `.json`, `.html`, …) | 2 MB; about the first 24,000 characters are read |
| PDFs with a text layer | 25 MB |
| Word (`.docx`), OpenDocument (`.odt`) and RTF files, text only | 25 MB (RTF 2 MB) |
| Selected text | about 24,000 characters |
| A link | Saved or remembered as an address; the page is not fetched |

Pictures, scanned PDFs, old `.doc` files, spreadsheets, slides, archives,
programs, audio and video are turned away with a short reason. Only the
first of several dropped files is taken.

With a local model in Ollama, raise its context
(`OLLAMA_CONTEXT_LENGTH=16384`) to have long files summarized whole.

## Reminders, timers and notes

Ask the way you would ask a person. AlwaysBot understands these itself,
without the model:

- "remind me in 20 minutes to stretch", "remind me Friday at 4pm to send
  the report", "wake me up at 6:30 tomorrow"
- "remind me every weekday at 8 to stand up", "every 30 minutes to drink
  water"
- "set a timer for 10 minutes": a countdown shows above the pet
- "what are my reminders?", "cancel my reminders"
- "take a note: call Sam about the GPU", "save this as a note" (the last
  answer), saved into `AlwaysBot/Notes/` in your notes folder
- "mute until 3", "be quiet for an hour", "you can talk again"

Reminders reach up to 7 days ahead and survive a restart. When one is due,
the pet picks up an envelope and taps once, softly (silently during
do-not-disturb, a call or with the mic off). During a full-screen film or
presentation it waits until the window is gone.

All of these also work in `alwaysbot chat` and the terminal face
([In the terminal](desktop.md#in-the-terminal)).

## Moves and tricks

Ask it to dance, spin, bounce, wiggle or wink. Each character also has
signature moves of its own: ask for one ("give me a wave") or type
`/move wave` (`/move` alone picks one).

Left alone, it shows off now and then. When nobody has touched the keyboard
or mouse for 30 seconds and nothing is playing, it may pull a big stunt:

| Stunt | Ask with |
|---|---|
| Swing across the screen on a rope | "Tarzan", "do a swing" |
| Hop up window steps and plant a flag on top | "plant a flag", "climb the stairs" |
| Get fired from a cannon | "human cannonball", "fire the cannon" |
| Ride a zip line to a lower window | "do a zip line" |
| Float up on a balloon, parachute down | "balloon ride", "up, up and away" |
| Fly around on a helicopter backpack until it crashes into the top or a side | "helicopter backpack", "fly around" |
| Shower in ones and zeros at a side of the screen, then get blown dry | "take a shower", "binary shower" |
| A friend (another of your characters) drops by to wave | "invite a friend" |

After each one it rests, and it waits a good while before doing the same one
again: at the middle activity setting 3 minutes and half an hour, less when
livelier. Ask, and it does any of them right away.

Come back mid-stunt and it finishes the one under way, then settles down.
Switching desktops never plays an animation.

A few things you can set off yourself:

- **Parachute:** carry it near the top of the screen and let go gently.
- **Throw:** let go while moving the mouse. Thrown hard into a side, it
  smacks flat against it and slides down, dazed. Carrying it fast right
  up to the side of the screen and letting go there does the same.
- **Dizzy:** shake it while carrying it.

It also knocks on the glass from the inside once in a while, appears and
vanishes in a puff of smoke when it starts and quits, and sweats when the
computer works hard (below).

## Getting up to a window

The pet climbs the side of any window whose bottom edge it can reach, which
is nearly all of them where windows are tiled. Where they float, one may hang
too high: then, now and then, it walks under a side of the window, throws a
grappling hook up to the bottom edge, hauls itself up the line and climbs on
to the top. From there it gets about as usual.

This is part of walking and climbing: it also happens while you use the
computer and with **Big stunts** off. A calmer pet does it less often. Ask
for it with "grappling hook" or "climb a window"; with no window hanging out
of reach, it swings across on a rope instead. If the window moves or closes
on the way up, the pet drops.

It needs to know where the windows are, as standing on them does: on
Hyprland, Sway, X11 and a Mac.

## Touch commands

| Gesture | What it does |
|---|---|
| Stroke it (move the pointer back and forth over it) | It purrs and glows. Nothing is sent anywhere. |
| Poke it (a quick click) | It opens its newest envelope, or says what it is busy with. |
| Shake it while it talks, answers or listens | Stop, like the stop button |
| Throw it hard against a side on Windows with stunts on | It hits the side and slides down. Do-not-disturb stays unchanged. |
| Flick it hard to one side from well away on Linux or macOS | It hides at that side with do-not-disturb on |
| Set it down gently in a bottom corner | Do-not-disturb on; it curls up and sleeps |
| Drop a file or text on it | See [Hand it things](#hand-it-things) |

Ordinary clicking, carrying and throwing never count as gestures. A hidden
or sleeping pet comes back when you pick it up, talk to it or turn
do-not-disturb off. Turn gestures off with **Touch commands** on the Pet
tab (`pet_gestures = false`).

## Sweating when the computer works hard

When the processor, memory or swap stays nearly full for half a minute, the
pet sweats, fans itself and walks slower, in short bouts with breaks
between them; when it gets close to the limit it sits down and pants. It
skips big stunts until the load is gone.

To know, it reads only the totals in `/proc/stat` and `/proc/meminfo` every
five seconds: no program names, nothing saved, nothing sent. Turn it off
with "Sweat when the computer works hard" (`pet_sweat = false`).

## Music and video

On Linux the pet notices music and video playing:

- **Music:** it dances along now and then, starting a few seconds after the
  music does, and sways where it is in between.
- **Video:** it settles down to watch with a bag of popcorn, and does no
  stunts. Some characters can't sit still: the cat wanders off during a film.

Each character has its own way of doing both. The face window joins in too:
it sways to music now and then and watches films with popcorn.

Turn either off on the Pet tab ("Music and video"; `pet_music` and
`pet_video`). How it tells them apart is on [the voice page](voice.md#music-and-video).

## Notifications

With **Notice desktop notifications** on (Privacy tab, off by default), the
pet glances up when a notification comes. "What was that?" reads the newest
one. See [Clipboard, screen and notifications](context.md#noticing-notifications).

## Settings

All on the settings window's **Pet** tab, or under `[bot]` in
[the configuration](configuration.md):

| Setting | What it does | Key |
|---|---|---|
| Character | Which character it is | `alwaysbot character use <name>` |
| Size | Small, medium (the character's own size) or large | `pet_size` |
| How active | From calm (mostly sits and naps, uses less CPU) to lively | `pet_activity` (1 to 5, default 3) |
| Little surprises | Ta-da poses, laps, tricks of its own, parachute, dizzy, knocking on the glass | `pet_surprises` |
| Big stunts | The rope swing, flag, cannon, zip line, balloon, helicopter backpack, binary shower, throwing it into a side | `pet_stunts` |
| Visitors | Another of your characters drops by now and then | `pet_visitors` |
| Puff of smoke | Appearing and vanishing in a puff (also off with reduced motion) | `pet_puff` |
| Sweating | Sweating while the computer works hard | `pet_sweat` |
| Music and video | Dancing to music, watching videos | `pet_music`, `pet_video` |
| Touch commands | The gestures above | `pet_gestures` |
| Hide the chat after | Closes the pet's chat after 1 to 30 minutes without use; 0 leaves it open | `pet_chat_hide_minutes` (default 0) |
| Easter eggs in the chat | Playful requests such as "flip a coin" | `easter_eggs` |

The chat's light or dark look and accent color follow the face window
([Light, dark and the accent color](desktop.md#light-dark-and-the-accent-color)).

## Monitors and workspaces

On Hyprland you can choose where the pet lives, under "Where it lives" on
the Pet tab or under `[pet]`:

| Setting | What it does |
|---|---|
| `monitor = "follow"` (default) | It is on the monitor you work on, at once, with no animation |
| `monitor = "primary"` | It stays on the first monitor |
| `monitor = "DP-1"` | It stays on that monitor (`hyprctl monitors` lists names) |
| `workspace = "follow"` (default) | It shows on every workspace you switch to |
| `workspace = "stay"` | It stays on the workspace it started on |

On other desktops it stays on the monitor it started on and shows on every
workspace.

## Setting it up on Ubuntu with Hyprland

```sh
sudo apt install libgtk-layer-shell0
```

Then start AlwaysBot and pick **Pet mode on/off** in the tray menu. A key
bind in `hyprland.lua` sends it out and calls it back:

```lua
hl.bind("SUPER + P", hl.dsp.exec_cmd("alwaysbot-desktop --toggle-pet"))
```

(`bind = SUPER, P, exec, alwaysbot-desktop --toggle-pet` in a
`hyprland.conf`.)

On Wayland, pet mode needs the layer-shell protocol (Hyprland, Sway, KDE
Plasma; not GNOME) and `gtk-layer-shell` (Arch: `gtk-layer-shell`); without
them the simple window appears instead and says why. On GNOME the pet roams
through XWayland: the welcome window and the face's chat offer **Restart as a pet**, which starts
AlwaysBot again that way (or start `alwaysbot-desktop --x11` yourself); later
starts keep doing that while pet mode is on. Hyprland and Sway tile a pet
that runs with `--x11`, so there it lasts for that one start only. On Hyprland the pet is a
layer surface named `alwaysbot-pet`, so `layerrule`s match it, not window
rules. On X11 it needs a compositor. It finds windows to stand on under
Hyprland, Sway and X11; elsewhere it keeps to the floor and the screen's
sides.

Without a graphics card doing the drawing, the pet uses about a third of a
CPU core. Start the app with `ALWAYSBOT_PET_DEBUG=1` to see in the terminal
what the pet recognizes. It also prints what holds its tricks back
whenever that changes (such as "tricks held back: keyboard or mouse used
in the last 30 seconds: big stunts wait"), and every ten minutes how it
spent its time and which tricks it started.

When nobody has talked to the bot for five minutes the bot falls asleep,
and the pet naps too, but not for good: it gets up after a few minutes,
carries on as usual (tricks included) and naps again by turns. How long
each lasts follows the activity setting. In do-not-disturb it sleeps
throughout.

## Characters

AlwaysBot comes with three: the robot (the default), Ferris the Rust crab,
and a black kitten. Pick one on the Pet tab, which shows a moving preview,
or with `alwaysbot character use ferris`. `alwaysbot character list` shows
what you have.

<p align="center">
  <img src="images/pet-poses.png" width="900" alt="The robot in the dark look, Ferris in the light look and the kitten in the dark look, each standing, walking, falling, climbing, sitting, sleeping, being held and performing">
</p>

<p align="center">
  <img src="images/character-picker.png" width="360" alt="The Pet tab of the settings window with the cat chosen, a moving preview of the kitten and who made it">
</p>

### More from the character store

Characters other people made are in the
[character store](https://characters.alwaysbot.org/), where you can watch
them move. Press **Get more characters…** on the Pet tab, **Show** to try
one and **Add** to keep it. Or from a terminal:

```sh
alwaysbot character browse                # what the store has
alwaysbot character browse --sort popular
alwaysbot character add <name> --use      # add it and make it the pet
alwaysbot character remove <name>
```

AlwaysBot goes online for the store only when you ask, and never adds or
updates a character by itself. Every file is checked against the store's
signed list before it is saved, and a character is added whole or not at
all. When the store is busy, AlwaysBot waits a moment and asks again before
it says so; **Try again** picks up where it stopped. "Popular" sorts by thumbs-up votes on each
character's issue on GitHub
([how votes work](https://github.com/jaschadub/alwaysbot-characters/blob/main/CONTRIBUTING.md#votes-and-the-popular-order));
AlwaysBot never reports which characters you add.

### Making your own

A character is a folder with a `character.toml` and one picture per moving
part. AlwaysBot moves the parts and draws the face, so every mood and trick
works. Optional files add its own looks while it listens, speaks and works
(`states.toml`), its own way with music and films (`media.toml`), a helmet it puts on
before big stunts (`habits.toml`), its own moves (`moves.toml`), what it says as it starts
one (`lines.toml`), the style of its Info Sheet (`sheet.toml`) and props
it brings into short scenes (`props.toml`): a locker it climbs into to
sleep, or something it plays with now and then while you are away. Packs
are pictures and settings only; nothing in one is ever run.

```sh
alwaysbot character folder              # where to put it
alwaysbot character check <folder>      # check it
alwaysbot character preview <folder>    # a page that shows it moving
```

[characters/SKILL.md](https://github.com/jaschadub/AlwaysBot/blob/main/characters/SKILL.md)
is the step-by-step guide (a coding agent can follow it to make a pack from
a picture), and the store's
[contributing guide](https://github.com/jaschadub/alwaysbot-characters/blob/main/CONTRIBUTING.md)
says how to share one.
