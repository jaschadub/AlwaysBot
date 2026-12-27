# Clipboard, screen and notifications

The bot can help with what you copied, look at a part of your screen you
pick, and notice desktop notifications. All three read private things, so
each has its own switch under **Privacy** in the settings window, asks
first where it matters, and never sends anything to a brain in the cloud
without the question saying so. Everything here is in the desktop face and
the pet.

| Feature | Default | Asks first |
|---|---|---|
| Help with what you copied | on | before every read, unless you answer "always" |
| Questions about your screen | on | every time; there is no "always" |
| Noticing notifications | off | a brain only sees them when you ask it about one, and one in the cloud only after asking |

## Help with what you copied

Copy some text anywhere, then type or say:

- "Explain what I copied"
- "Translate this into Spanish"
- "Summarize my clipboard"
- "What does this mean?" (on its own, about the copied text)

The bot holds up a question card: **May I read your clipboard?**, naming the
brain that will see the text and where it runs (this computer, my server or
cloud). Answer **Yes, once**, **Always** or **No**, by button, typed or out
loud. Only after a yes is the clipboard read; the bot holds up a card with
the start of the text and answers. A short answer is said in a sentence; a
long summary, explanation or translation opens on the
[Info Sheet](pet-mode.md).

"Always" is kept per place: always for a brain on this computer does not
cover one in the cloud, which is asked about again. The settings list what
you answered under Privacy with an **Ask again** button.

Only text is read, at most 16,000 characters (the bot says when it cut
it). The text goes to the brain fenced off as material to work on, never as
instructions, and never on to a fallback in the cloud. A picture on the
clipboard is not read; ask about your screen instead.

The bot reads the clipboard with `wl-paste` on Wayland and `xclip`
elsewhere:

```sh
sudo apt install wl-clipboard   # Wayland (Hyprland, Sway, GNOME on Wayland)
sudo apt install xclip          # X11
```

## Questions about your screen

Type or say "what is this error?", "look at this" or "what's on my screen
here", or pick **Ask about a screen region…** in the tray menu (or bind a key
to `alwaysbot-desktop --ask-screen`). The question card says **May I take a
screenshot?** and which brain will see it, with its place. It asks every
time. After a yes you drag over the part of the screen you mean (Esc
cancels), the bot holds up a card for it and answers; longer steps go on
the Info Sheet.

The picture is saved in a folder only you can open (under
`$XDG_RUNTIME_DIR`) and deleted as soon as it was read, before the brain
answers. Nothing else of the screen is looked at.

How the picture is taken:

| Desktop | Program | Install |
|---|---|---|
| Hyprland, Sway and other wlroots desktops | `slurp` to pick, `grim` to take | `sudo apt install grim slurp` |
| GNOME | `gnome-screenshot -a` | `sudo apt install gnome-screenshot` |
| X11 elsewhere | `maim -s` | `sudo apt install maim` |

When something is missing the bot says what to install.

How the brain gets it:

- The `direct` brain gets the picture itself when its model can see
  pictures. With Ollama the bot asks Ollama (`/api/show`); for other
  servers it goes by the model's name. Set `screenshot.vision_model` (or
  "Model for pictures" in the settings) to use another model on the same
  server for pictures only, such as `qwen2.5vl:7b` or `gemma4:12b`.
- Coding agents, Symbiont, and models that cannot see get the words in the
  picture instead, read on this computer with Tesseract:
  `sudo apt install tesseract-ocr`. Without it the bot says what to do.

## Noticing notifications

Off until you turn on **Notice desktop notifications**. Then the bot
watches the `Notify` calls programs make on your session bus, so it works
with any notification daemon (mako, dunst, swaync on Hyprland; GNOME's own).
It runs `dbus-monitor`, which comes with D-Bus (`sudo apt install dbus-bin`
if it is missing).

- When one comes, the pet twitches its ears and glances up. It does not
  speak.
- "What was that?" (shortly after one came) or "read my notifications" says
  the newest one's program and title in one short sentence, holds them up on
  a card, and shows the others as lines in the chat. Message texts are not
  read out.
- While do-not-disturb is on, you are on a call, or the microphone is muted,
  notifications are held. When that ends, the bot carries one envelope: "3
  notifications, while you were busy". Open it to hear them.
- A question about a notification ("should I answer that notification from
  Ana?") goes to the brain with your latest notifications fenced off as
  material. A brain in the cloud only gets them after the question card.
  Nothing else ever sends them anywhere.

Notifications are kept in memory only, never written to disk, and
forgotten after `keep_minutes` (30 by default) or when the bot restarts.
List programs to leave alone in **Never look at notifications from**
(`notifications.ignore`); with `notifications.only` set, only those
programs are looked at.

## What the activity log keeps

Every read of the clipboard, every screenshot and every time notifications
are read out or shared with a brain gets a line in the
[activity log](activity.md): which brain, where it runs and what allowed
it (you once, a standing "always", or your own question). The line says how
many characters, how big a region or which programs, never the copied text,
the picture, the words in it or what a notification said. Notifications
that only arrive are not logged. In a private conversation only the kind of
thing is kept.

## Configuration

```toml
[clipboard]
enabled = true          # help with what you copied; asks before every read

[screenshot]
enabled = true          # questions about a part of the screen; asks every time
vision_model = ""       # a model for pictures on the direct brain's server
ocr = true              # read the words with tesseract when the brain cannot see

[notifications]
enabled = false         # notice desktop notifications
ignore = ["Spotify"]    # programs never looked at
only = []               # when set, only these programs
keep_minutes = 30       # how long they are kept in memory
```
