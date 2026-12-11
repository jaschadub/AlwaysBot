# The face

AlwaysBot has a face with moods: a small window on your desktop, a pet that
roams your screen, or two eyes and a mouth in a terminal. All three are
driven by the same behavior.

## On the desktop


```sh
alwaysbot-desktop        # installed from a package, or: cargo run --release -p alwaysbot-desktop
```

The same face as a small window that stays on top of your other windows:
no frame, just the head. Drag it where you like. It shows the same moods and
tricks, driven by the same behavior as the terminal face.

Only one AlwaysBot runs at a time. Starting it again (from the menu, a
second installed copy, or autostart racing a click at login) brings the
running one forward instead of opening another, and `alwaysbot face` and
`alwaysbot listen` refuse to start beside it, since both would hear the
wake word and answer. `alwaysbot chat` and the other commands work
alongside it.

- Start typing, double-click the face or press the speech-bubble button and
  it opens into a chat. Esc closes it again, or stops a reply that is taking
  too long.
- Short answers come on a card the face holds up; long ones, such as a
  summary, open on the [Info Sheet](pet-mode.md) next to it.
- The moon button turns do-not-disturb on and off; the dash hides the window.
- To make the face larger or smaller, drag the small corner at the bottom
  right of the head (it shows with the buttons), or hold Ctrl and turn the
  mouse wheel over the face. The whole face scales, from three quarters of
  its usual size to two and a half times, and is drawn sharp at every size.
  With the chat open, the corner at the bottom right of the chat sets its
  width and height. Double-click either corner for the usual size. Both
  sizes are remembered (in `face-size` in AlwaysBot's folder).
- The tray icon brings it back, opens the chat, switches do-not-disturb, the
  microphone and a [private conversation](memory.md#private-conversation),
  finds a model on this computer (the [first start](install.md#first-start)
  window), asks about a part of your screen
  ([Clipboard, screen and notifications](context.md); also
  `alwaysbot-desktop --ask-screen`), gives the [morning brief](brief.md)
  and quits.
- The tray icon also shows how the bot is set. With the microphone off (you
  muted it, or it [muted itself for a call](voice.md)) the head glows red
  and wears a red badge with a slash; with do-not-disturb on it glows violet
  and wears a sleep mask with closed eyes; with both, the mask, the badge and
  the red glow. Hovering over the icon says the same in words, and the menu
  items say what they will do ("Turn the microphone back on").

  <p align="center">
    <img src="images/tray-states.png" width="640" alt="The tray icon on a dark and a light panel: normal, microphone off (red glow and a slashed red badge), do not disturb (violet glow and a sleep mask with closed eyes) and both, at full size and at tray sizes">
  </p>

- The face wears the same signs: headphones while the microphone is off and
  a sleep mask while do-not-disturb is on, over its eyes while it sleeps and
  pushed up while it is awake. So does every [pet character](pet-mode.md#characters).
- Settings (tray menu, or the gear next to the message box) cover what people
  change most: name and personality, which brain answers and its fallback,
  the model, the voice, microphone and speakers (picked from lists with
  readable names), the wake word's strictness, talking over the bot and
  echo canceling, the hotkey and quiet hours. Saving takes effect at once; everything else stays in the
  configuration file.

<p align="center">
  <img src="images/chat.png" width="560" alt="The face window opened into a chat, in the dark and the light look: questions about the weather and a fact to remember, with the bot's answers">
</p>

Every mood, drawn by the same behavior as the terminal face:

<p align="center">
  <img src="images/face-moods.png" width="840" alt="The face window in each mood: neutral, happy, excited, listening, thinking, surprised, confused, sad, angry, sleepy, asleep with do-not-disturb on, and neutral in the light look">
</p>

<p align="center">
  <img src="images/settings.png" width="700" alt="The settings window: name, personality, location and easter eggs; which brain answers and its fallback, the model, the tools preset and the voice">
</p>

The settings window has six tabs: **Bot** (name, personality, easter eggs),
**Look** (light or dark, the accent color), **Pet** (character, size, how
active it is, surprises and stunts), **Brain** (who answers, the fallback,
models), **Voice** and **Privacy** (what tools may do, your location, quiet
hours). Save works from every tab, and the window opens on the tab you used
last.

Tips for writing the bot's personality are in
[Personality](personality.md#writing-a-good-personality).

Building it yourself needs Rust 1.92 and the WebKitGTK libraries, see
[Install](install.md#building-the-desktop-face). Once [voice](voice.md) is set up the window hears and speaks like the terminal
face: three more buttons appear for talking right now, switching the
microphone off and stopping, and the tray gains a microphone switch. Start it
with `--no-voice` to keep it silent this once, or switch to
[text-only chat](voice.md#text-only-chat) (`/text`, the tray or the settings)
to keep the microphone closed and the replies unspoken until you switch back.
The buttons appear as soon as the bot can hear (a Whisper model is enough); the Voice part of the settings lists
push-to-talk, spoken replies, hands-free and talking over, each marked ready
or with what it still needs, and has a microphone test: a level bar and what
the bot heard when you say something.

### Light, dark and the accent color

The face, its chat, the pet's chat and the settings are light or dark as
your desktop is set, and follow a change at once. The choice is read from
the GNOME interface settings (`color-scheme`, else a GTK theme with "dark"
in its name), which Ubuntu's Appearance settings write; elsewhere set it
with `gsettings set org.gnome.desktop.interface color-scheme prefer-light`
(or `prefer-dark`). With nothing chosen it stays dark. To keep AlwaysBot
light or dark whatever the desktop says, pick it under **Look** in the
settings, or set `theme = "light"` (or `"dark"`, `"system"`) under `[bot]`.

The **accent color** tints your side of the chat, the Send button,
highlighted words and the face's resting glow, in the window and in pet
mode. Pick one of six (teal, blue, violet, pink, orange, green) or keep
**the character's color**, the default: a character pack can bring its
own (Ferris is orange, the cat pink; one without stays teal). In the file
it is `accent = "violet"` under `[bot]`, or `"character"`. There is no free
color picker: AlwaysBot makes the light and dark tints from the color
itself and keeps every text on them at a contrast of at least 4.5:1, so no
choice makes the chat hard to read. The amber label on answers that left
this computer is never tinted, so no color can hide it. Moods still color
the eyes as before.

Both settings are left out of the file while they are at their defaults,
so older versions of AlwaysBot still read it.

Only the head, its caption and the speech bubble take clicks; the see-through
area around them lets clicks through to the window underneath.

A face that is running can be reached from outside, for key binds and
scripts: `alwaysbot-desktop --talk`, `--toggle-mute`, `--toggle-dnd`,
`--show`, `--chat`, `--toggle-pet`, `--toggle-text-only` (or
`--text-only-on` and `--text-only-off`), `--ask-selection` and `--quit`. Starting it a second time shows the one that runs.

### Ask about selected text

Select some text in any window and press Ctrl+Alt+A
(`voice.selection_hotkey`, also in the settings under Voice; empty turns it
off). The bot catches the selected text as if you had dropped it on it and
offers its choices: summarize it, save it to your notes (with a writable
notes folder), remember it (when it is short), or type a question about it. Only the selection is read (the "primary selection", what you last
highlighted), never the clipboard, and nothing goes to a brain until you
pick what to do. At most 256 KB is read, of which the bot keeps about the
first 24,000 characters, and a clipboard program that does not answer within
two seconds is stopped.

It needs a small program to read the selection:

```sh
sudo apt install wl-clipboard    # Wayland: wl-paste
sudo apt install xclip           # X11: xclip (xsel works too)
```

On Wayland the app cannot register the key itself, so bind one in your
desktop to `alwaysbot-desktop --ask-selection`; on Hyprland:

```ini
bind = CTRL ALT, A, exec, alwaysbot-desktop --ask-selection
```

This is untested on Hyprland and other Wayland desktops so far, and
`wl-paste` reads the selection only on desktops that let it (GNOME may not).

### Start at login

Starting at login is off until you turn it on: **Start at login** in
Settings (the Bot tab), or from a terminal:

```sh
alwaysbot autostart on       # or off, or status
```

Either writes an XDG autostart entry, `~/.config/autostart/alwaysbot.desktop`
(under `$XDG_CONFIG_HOME` when that is set), which GNOME, KDE Plasma, Xfce,
Cinnamon, MATE, LXQt and most other desktops start when you log in. It starts
`alwaysbot-desktop` when that is the installed program, the AppImage file
itself when you run the AppImage (from Settings, since the AppImage has no
`alwaysbot` command), and otherwise the program by its full path. Off removes
the entry. A file of that name you wrote yourself is never replaced or
removed.

Hyprland and Sway do not read autostart entries. Add a line to your
configuration instead:

```ini
# hyprland.conf
exec-once = alwaysbot-desktop
```

On Sway, `exec alwaysbot-desktop` in its configuration. Under uwsm, or with
`dex -a` run from `exec-once`, the autostart entry works too.

On Wayland the desktop, not the app, decides whether the window stays on
top and whether a global hotkey works; [Wayland](wayland.md) has the window
rules and key binds. The face can also leave its window and roam the
screen: see [Pet mode](pet-mode.md).

## Chat commands

A message that is a single word with a slash in front is a command for
AlwaysBot itself; it is answered at once and never sent to the brain. They
work in every chat: the desktop face, the pet, `alwaysbot face` and
`alwaysbot chat`.

| Command | Also | What it does |
|---|---|---|
| `/clear` | `/reset`, `/new` | starts the conversation fresh; saved facts and the journal stay ([Memory](memory.md)) |
| `/private` | `/incognito` | turns a private conversation on or off; nothing is saved while it is on ([Memory](memory.md#private-conversation)) |
| `/text` | `/textonly`, `/text-only`, `/typing` | switches to [text-only chat](voice.md#text-only-chat) and back |
| `/move` | `/trick` | shows off a move: `/move dance`, a character's own such as `/move kick`, or any with no name ([Pet mode](pet-mode.md)) |
| `/activity` | `/log`, `/done` | opens the [activity log](activity.md): what the bot did for you and which permission allowed it |
| `/known` | `/aboutme`, `/remembered` | opens what the bot [knows about you](memory.md#what-i-know-about-you), to change or delete |
| `/help` | `/commands` | lists the commands |

Type `/` in the chat of the desktop face or the pet and a list of the
commands opens above the message box, each with what it does; it narrows as
you type, and an alias finds its command too (`/res` shows `/clear`). Up and
Down pick one, Tab or a click fills it in, Enter fills it in and sends it
once it is complete, and Esc closes the list without closing the chat. In
`alwaysbot face` the matching commands show in the line at the bottom and
Tab fills in the first one. `alwaysbot chat` reads plain lines and has no
completion.

## In the terminal

```sh
alwaysbot face
```

```
       ▄▀▀▀▄     ▄▀▀▀▄
       ▀   ▀     ▀   ▀

            ╰───╯
          Pixel · happy
```

Two eyes and a mouth that follow the bot's mood: it looks around while it
thinks, moves its mouth while it answers, blinks, does its tricks, gets drowsy
when you leave it alone and wakes with a start when you come back. Start
typing and the face makes room for a chat; the last answer stays under the
face when the chat is closed.

| Key | What it does |
|---|---|
| any letter | opens the chat and starts a message |
| Enter | sends the message |
| Tab | fills in a [chat command](#chat-commands) being typed, else opens or closes the chat |
| Esc | stops a reply that is taking too long, or closes the chat |
| PgUp / PgDn | scrolls the chat |
| Ctrl+D | turns do-not-disturb on or off |
| y, a, n, N | answer a tool that [asks first](permissions.md): yes, always, no, never |
| Ctrl+C | quits |

Once [voice](voice.md) is set up, the face hears and speaks too: say the wake
word and it looks at you, listens, thinks and answers out loud, with its mouth
moving while it talks. Typed questions are answered out loud as well. With
only some of voice set up it does what it can: with just the Whisper model
Ctrl+L (or the microphone button) listens and the answer is written, and
without a wake word the hint offers Ctrl+L instead.

| Key | With voice |
|---|---|
| Ctrl+L | listen now, without the wake word |
| Ctrl+O | microphone and voice off, or on again |
| Esc | stop talking or listening |

`alwaysbot face --no-voice` keeps it silent; `alwaysbot face --voice` insists
on voice and says what is missing. With [text-only chat](voice.md#text-only-chat)
on, the face starts silent; `/text` in its chat switches it. Do-not-disturb turns the wake word and the
voice off but leaves typing alone.

Switching the microphone off really closes it: the bot lets go of the device,
so your desktop's microphone indicator goes out, and it stays off after a
restart until you switch it on again (the choice is kept in `mic.json` next
to the configuration). Do-not-disturb closes the microphone too, because
there is no wake word to listen for; push-to-talk opens it just for that one
question. `alwaysbot listen`, the voice loop on its own, has no mute: it
holds the microphone while it runs, so stop it to let go.

The desktop face and the pet also mute themselves while you are on a call
and come back after it; see [On a call](voice.md#on-a-call).
While a video plays they keep from talking over it, and the pet dances now
and then to music; see [Music and video](voice.md#music-and-video).
