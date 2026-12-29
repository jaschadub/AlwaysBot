# The face

AlwaysBot has a face with moods: on a [pet](pet-mode.md) that roams your
screen, in a simple window on your desktop, or as two eyes and a mouth in a
terminal.

## On the desktop

Start AlwaysBot from your app launcher, or run `alwaysbot-desktop`. A new
install starts as the [pet](pet-mode.md); the simple window is for those who
like a bot that stays put, and for desktops that cannot show the pet. Switch
under Settings, **Pet**, or with `/pet`. The chat, the settings and the tray
menu below are the same for both.

The simple window stays on top, with no frame: just the head.
Drag it where you like. Clicks on the see-through area around it go to the
window underneath.

<p align="center">
  <img src="images/chat.png" width="560" alt="The face window opened into a chat, in the dark and the light look: questions about the weather and a fact to remember, with the bot's answers">
</p>

| To | Do |
|---|---|
| Chat | Start typing, double-click the face, or press the speech-bubble button. Esc closes the chat or stops a slow reply. |
| Write more than one line | Shift+Enter starts a new line; Enter sends. The message box grows with the text, up to six lines, and the pet's chat works the same. |
| Talk | Say its name, or press the microphone button (once [voice](voice.md) is set up) |
| Turn on do-not-disturb | The moon button |
| Hide it | The dash button; the tray icon brings it back |
| Resize it | Drag the corner at the bottom right of the head, or Ctrl and the mouse wheel. With the chat open, the chat's corner sets its size. Double-click a corner for the usual size. |
| Open Settings | The gear next to the message box, or the tray menu |

Every line in the chat has its time under it, and the date stands above the
first line of each day. Times follow your
[time format](configuration.md#time-format).

Short answers come on a card the face holds up (click it to close it); long ones open on the
[Info Sheet](pet-mode.md#talking-to-it) beside it. What the card already
says, such as the time, is said out loud but not written again under it.

**The tray menu** brings the face back, opens the chat, switches
do-not-disturb, the microphone, a
[private conversation](memory.md#private-conversation) and pet mode, picks
who answers, asks about part of your [screen](context.md), gives the
[morning brief](brief.md) and quits.

**The tray icon** shows how the bot is set: a red glow and slashed badge
while the microphone is off, a violet glow and sleep mask during
do-not-disturb. The face and every pet character wear headphones and a
sleep mask for the same.

<p align="center">
  <img src="images/tray-states.png" width="640" alt="The tray icon on a dark and a light panel: normal, microphone off (red glow and a slashed red badge), do not disturb (violet glow and a sleep mask with closed eyes) and both, at full size and at tray sizes">
</p>

<p align="center">
  <img src="images/face-moods.png" width="840" alt="The face window in each mood: neutral, happy, excited, listening, thinking, surprised, confused, sad, angry, sleepy, asleep with do-not-disturb on, and neutral in the light look">
</p>

Only one AlwaysBot runs at a time: starting it again brings the running one
forward. `alwaysbot chat` and other commands work alongside it.

### Settings

<p align="center">
  <img src="images/settings.png" width="700" alt="The settings window: name, personality, location and easter eggs; which brain answers and its fallback, the model, the tools preset and the voice">
</p>

| Tab | What is there |
|---|---|
| **Bot** | Name, [personality](personality.md#writing-a-good-personality), easter eggs, start at login |
| **Look** | Light or dark, the accent color, the Info Sheet's style |
| **Pet** | The pet or the simple window, character, size, how active, surprises and stunts ([Pet mode](pet-mode.md#settings)) |
| **Brain** | [Who answers](brains.md), the fallback, models |
| **Voice** | Downloads, wake word, microphone test, voice, talking over, hotkeys ([Voice](voice.md)) |
| **Privacy** | What tools may do, your location, quiet hours, what it did and what it knows |

Saving takes effect at once. Everything else is in the
[configuration file](configuration.md).

### Light, dark and the accent color

AlwaysBot follows your desktop's light or dark setting (GNOME's
`color-scheme`, which Ubuntu's Appearance settings write), and stays dark
when nothing is set. To pin it, pick light, dark or system under **Look**
(`theme` under `[bot]`).

The **accent color** tints your side of the chat, buttons and the face's
glow. Pick teal, blue, violet, pink, orange or green, or keep **the
character's color** (Ferris is orange, the cat pink). Every choice keeps
text readable, and the amber "left this computer" label is never tinted.

The **Info Sheet** (long answers) comes in five styles: plain, rolled
paper, a terminal, a parchment note and a hanging scroll. Keep **the
character's style** (Ferris brings the terminal; a character without one
gets plain), or pick one under **Look** (`sheet` under `[bot]`). Code
keeps its colors and its Copy button in every style.

### Ask about selected text

Select text in any window and press Ctrl+Alt+A. The bot catches it as if
you had dropped it on it, and offers to summarize it, save it to your notes,
remember it, or answer a question about it. Only the selection is read,
never the clipboard.

It needs `wl-clipboard` (Wayland) or `xclip` (X11):

```sh
sudo apt install wl-clipboard    # or: xclip
```

On Wayland, bind the key in your desktop instead; on Hyprland:

```lua
hl.bind("CTRL + ALT + A", hl.dsp.exec_cmd("alwaysbot-desktop --ask-selection"))
```

(`bind = CTRL ALT, A, exec, alwaysbot-desktop --ask-selection` in a
`hyprland.conf`.)

### Start at login

Off until you turn it on: **Start at login** on the Bot tab, or
`alwaysbot autostart on` (`off`, `status`). On GNOME, KDE Plasma, Xfce and
most desktops it writes an entry in `~/.config/autostart`. On Hyprland and
Sway, which don't read those, it adds one marked line to your own
configuration instead, and turning it off removes that line:

```lua
-- AlwaysBot: start at login (added by AlwaysBot; its Start at login switch removes it)
hl.on("hyprland.start", function() hl.exec_cmd("/usr/bin/alwaysbot-desktop") end)
```

(That is for `hyprland.lua`. In a `hyprland.conf`, which Hyprland reads up
to 0.56, the line is `exec-once = …`; on Sway it is `exec …` in
`~/.config/sway/config`.) A configuration
kept in a dotfiles folder and linked into place is edited through the link.
If the file doesn't exist yet, AlwaysBot leaves it alone and asks you to add
the line yourself, since a new file would replace the compositor's defaults.

### Key binds and scripts

A running face takes commands from outside: `alwaysbot-desktop --talk`,
`--toggle-mute`, `--toggle-dnd`, `--show`, `--chat`, `--toggle-pet`,
`--toggle-text-only`, `--ask-selection`, `--ask-screen`, `--canvas` and
`--quit`. On
Wayland, bind keys to these; see [Wayland and Hyprland](wayland.md).

## Pictures in the chat

An answer can show pictures: from the web or from this computer. Click one
to open it in your usual image viewer. Pictures from a few known sites load
by themselves; for any other the chat shows a button with the site's name
first ([which sites](configuration.md#pictures-in-answers)). Copies are
deleted with `/clear` and when AlwaysBot starts. The terminal shows the
address instead.

## Chat commands

A word with a slash is a command for AlwaysBot itself, answered at once
and never sent to the brain. A few take words after them.

| Command | Also | What it does |
|---|---|---|
| `/clear` | `/reset`, `/new` | Start the conversation fresh; saved facts stay ([Memory](memory.md)) |
| `/canvas` | `/sheets` | Open the [canvas](canvas.md) |
| `/retry` | `/again` | Answer your last message again, in place of the answer it got |
| `/copy` | | Put the last answer on the clipboard |
| `/stop` | `/hush` | Cut off the reply, while it is spoken or still being written |
| `/search` | `/web` | Look something up on the web: `/search tide times in Porto` |
| `/private` | `/incognito` | A [private conversation](memory.md#private-conversation): nothing is saved |
| `/text` | `/textonly`, `/typing` | [Text-only chat](voice.md#text-only-chat) on or off |
| `/mute` | `/unmute`, `/mic` | Microphone off, or back on |
| `/dnd` | `/quiet`, `/donotdisturb` | Do not disturb: `/dnd` switches it, `/dnd 30m`, `/dnd until 3pm`, `/dnd off` |
| `/remember` | | Save a fact word for word: `/remember my bike is a Brompton` |
| `/forget` | | Forget something everywhere it was saved: `/forget my address` |
| `/known` | `/aboutme`, `/remembered` | What the bot [knows about you](memory.md#what-i-know-about-you) |
| `/activity` | `/log`, `/done` | The [activity log](activity.md) |
| `/reminders` | `/remind`, `/alarms`, `/timers` | List reminders; `/reminders clear` cancels them; `/remind 5pm call Sam` sets one |
| `/watches` | `/watch`, `/alerts` | What the bot watches for you; `/watch Dana`, `/watch calendar`, `/watches stop Dana` |
| `/brief` | `/morning` | The morning brief, now |
| `/screen` | `/screenshot` | Ask about a part of the screen you pick |
| `/move` | `/trick` | Show off a move: `/move dance`, `/move kick`, or any |
| `/character` | `/char`, `/look` | List the characters, or switch: `/character tux` |
| `/name` | `/rename` | Give the bot a new name: `/name Nova` |
| `/brain` | `/model` | Say what answers and where it runs, or switch: `/brain codex`, `/model gemma4:12b` |
| `/pet` | `/roam` | Switch between the pet and the simple window |
| `/settings` | `/preferences`, `/prefs` | Open the settings window |
| `/doctor` | | Run the [checks](troubleshooting.md) and say what is missing |
| `/version` | `/about` | Which AlwaysBot this is |
| `/quit` | `/exit` | Leave the chat; in the desktop app, quit AlwaysBot |
| `/help` | `/commands` | List the commands |

Most work in every chat. `/pet`, `/brief`, `/screen` and `/settings` need
the desktop app; elsewhere the bot says so. `/mute` needs a microphone, so
`alwaysbot chat` has none.

- `/retry` forgets the old answer only once a new one has arrived. A
  message that came with a file or a picture has to be handed over again.
- `/search` needs a brain that can [search the web](tools.md#looking-things-up-on-the-web); the bot
  says so when yours cannot.
- `/brain` and `/model` change your saved settings and take effect at once.
  A brain that is not installed or set up is refused, with what to do. When
  the new brain is not on this computer, the bot says where it runs.
- After `/name`, the wake phrase you recorded still wakes the bot; teach it
  the new one in Settings, Voice.

Type `/` and a list of commands opens; Tab or a click fills one in. In
`alwaysbot chat`, Tab fills in the command, or shows the ones that fit.

## In the terminal

```sh
alwaysbot face
```

```
       ▄▀▀▀▄     ▄▀▀▀▄
       ▀   ▀     ▀   ▀

            ╰───╯
              Pixel
```

The same moods in two eyes and a mouth. The line under the face names the
bot and, while it is busy, what it is doing (listening, thinking, talking or
asleep); a mood is never spelled out. Start typing and it makes room for
a chat.

| Key | What it does |
|---|---|
| any letter | Opens the chat |
| Enter | Sends the message |
| Tab | Fills in a [chat command](#chat-commands), else opens or closes the chat |
| Esc | Stops a slow reply or a voice, or closes the chat |
| PgUp / PgDn | Scrolls the chat |
| Ctrl+D | Do-not-disturb on or off |
| Ctrl+L | Listen now, without the wake word |
| Ctrl+O | Microphone and voice off, or on again |
| y, a, n, N | Answer a tool that [asks first](permissions.md): yes, always, no, never |
| Ctrl+C | Quits |

Once [voice](voice.md) is set up, it hears and speaks too.
`alwaysbot face --no-voice` keeps it silent this once.

Reminders and timers work here and in `alwaysbot chat` without the model:
"remind me in 20 minutes to stretch", "what are my reminders?", "cancel my
reminders". They are the same ones the desktop app has. They ring while
AlwaysBot is open somewhere, once: a chat leaves it to the desktop app or
the face when one of them runs. One that came due while nothing was open
is told at the next start, with the time it was for. A single message
(`alwaysbot chat "..."`) sets one only when something is open to ring it.

Turning the microphone off really closes it, so your desktop's microphone
indicator goes out, and it stays off after a restart until you turn it on.
