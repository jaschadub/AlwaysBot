# Pet mode

The face can also leave its window and roam the screen with a small body,
like the desktop pets of old: it walks along the bottom of the screen and
the tops of windows, steps off their ends and falls, climbs the sides of the
screen and of windows, rides along when you move the window it stands on,
sits, naps when the bot nods off, and keeps out of sight while something is
full screen. Click it to talk (it stops and turns to you, and its answers
show in a bubble above it; while its chat is open, or while it listens or
answers, it stays where it is, and one caught halfway up a window or the
side of the screen holds on there until you are done); drag it to carry it
somewhere else. Voice works
as with the window.

<p align="center">
  <img src="images/pet-dance.gif" width="720" alt="The robot, Ferris the crab and the black kitten doing their dance with music notes">
</p>

Switch it on and off from the tray ("Pet mode on/off"), under Pet in the
settings, with `alwaysbot-desktop --toggle-pet`, or with the window button
in the pet's chat. The choice is remembered in `desktop-mode` in AlwaysBot's folder.

Short answers come as a card the pet holds up over its head: the weather as
a picture and a temperature, a time, a date, a coin flip. When the answer is
also said out loud, the card is all the pet shows; the words are in the chat
if you want them. Click the card to open the chat. The face window holds the
same card over its bubble. The bot decides when an answer fits on a card;
the pictures come from a small fixed set and the text is always shown as
plain text, so a card cannot show anything but a picture and a few words.

**Hand it things.** Drag a text file, some selected text or a link onto
the pet (or onto the face in its window). It reaches up while you hold it
over it, catches it and holds it up, and offers what it can do:
**Summarize** first, then **Save to notes** (into `AlwaysBot/Inbox/` of the
first notes folder AlwaysBot may write to) and, for short text or a link,
**Remember it**. With a voice it asks "Shall I summarize it?" and then
listens for a few seconds, no wake word needed: "yes" summarizes (for a
link, saves), "no" puts it down, and naming a choice picks it. It only
listens when it could say the question, so never while muted, on a call,
in do-not-disturb or in text-only chat, and the microphone opens only
after its own voice has stopped. Say or type a question instead and it
answers about what it holds; ✕ or Esc puts it down. Only what you dropped is read, and only once
you choose what to do with it does it go to the brain, marked as material
to work on rather than instructions. Text files and PDFs are read as text
(up to about 24,000 characters; a longer one is cut and the bot is told).
A PDF's words are read by AlwaysBot itself, so a scanned PDF with no text
in it is turned away, and so are pictures and office documents for now. A link is
kept as its address: the bot does not fetch pages, so a link cannot be
summarized. The history keeps "Summarize notes.md", not the file itself.

What it takes:

| Dropped | What happens | Limit |
| --- | --- | --- |
| A plain text file of any kind: `.md`, `.txt`, code, `.csv`, `.json`, `.html`, `.log`, `.svg` and so on, in UTF-8 or an older Windows encoding (Windows-1252, Latin-1) | Summarize, Save to notes, or a question about it | 2 MB; the first ~24,000 characters are read |
| A PDF with a text layer | Its words are read by AlwaysBot itself, then as above | 25 MB, 20 seconds to read |
| A Word (`.docx`) or OpenDocument (`.odt`) file | Its text is read (no pictures, macros or linked files), then as above | 25 MB, and at most 20 MB once unpacked |
| An RTF file | Read without its formatting codes, then as above | 2 MB |
| Selected text from another program | As a text file; short text can also be remembered | ~24,000 characters |
| A link from a browser | Save to notes, remember it, or a question; the page is not fetched | One address |

Turned away, with a line saying why: pictures, scanned PDFs (no text in
them), old `.doc` files, spreadsheets and slides (`.xlsx`, `.ods`,
`.pptx`, `.odp`), other archives, programs, audio and video, folders, and
anything over the size limit. When several files are
dropped at once, only the first is taken. A local model only sees as much
as its context holds: Ollama's default context is smaller than 24,000
characters and it quietly drops the start of a longer prompt, so raise it
(`OLLAMA_CONTEXT_LENGTH=16384` for the Ollama service) to have whole long
files summarized.

Long answers, such as a summary or a list of steps, go on the **Info
Sheet**: the bot says one line and holds up a page, and a sheet of paper
unrolls next to it with the whole answer, formatted. Read it, pin it on top
(📌), copy it, or save it to your notes (into `AlwaysBot/Sheets/` in the
first notes folder AlwaysBot may write to); ✕ or Esc rolls it up again, and
the line it leaves in the chat opens it again. The sheet shows text only:
no pictures and nothing that runs, and a link asks before it opens in your
browser. Turn it off with "Info Sheet for long answers" in the settings, or
`info_sheet = false` under `[bot]`; long answers are then said in full and
kept in the chat. The face window uses the same sheet.

When the bot wants to use a tool that asks first, it holds up a card with
a key on it, the tool's name and where it reaches, and four answers: **Yes,
once**, **Always**, **No**, **Never**. Always and never are kept for that
tool, so it is not asked about again; see [Permissions](permissions.md).
While any question like this waits (a tool, the clipboard, a screenshot),
the pet stays where it is so the card is easy to reach: it stops walking and
climbing, a dance or move stops, a stunt under way is cut short, and nothing
new starts until you answer or the question times out. You can still pick it
up and carry it.

**Envelopes and reminders.** Ask for a reminder, alarm or timer the way you
would ask a person: "remind me in 20 minutes to stretch", "set an alarm for
2pm today to take a walk", "remind me 2pm take walk", "set a timer for 10
minutes", "wake me up at 6:30 tomorrow", "remind me Friday to send the
report". Spoken times work too ("2 p.m.", "two thirty pm", "half past two",
"noon", "14:00"). AlwaysBot sets it itself, without the model, and keeps it
in `reminders.json` in its folder, so it outlasts a restart (a reminder
missed while AlwaysBot was closed comes when it starts). If only the time
is missing it asks for the time and takes a short answer ("at 2", "in half
an hour"); a reminder with a time but no words asks what it is for. Anything
it cannot read itself goes to the model, which hands the reminder back to
AlwaysBot with a `[remind: 14:00 | take a walk]` tag; AlwaysBot checks the
time before setting it. You are never asked to say it differently.
Reminders reach up to 7 days ahead. "What are my reminders?" lists them and
"cancel my reminders" drops them. When one is due the pet
picks up an envelope and taps once, softly; no sound at all during
do-not-disturb, a call, text-only chat or with the microphone muted. The
envelope waits until you notice it: hover to see what it is ("A reminder,
for 3:00 PM"), and click it, or press the talk key, to open it. Only then
is the reminder shown and said. A reply that finishes after a minute
without a click or a key from you comes as a blue envelope too; opening it,
or the chat, shows the answer. The face window carries envelopes in the
corner of its head.

**Repeating reminders, timers and full-screen windows.** A reminder can
come back: "remind me every day at 9am to take my pills", "every weekday at
8 to stand up", "every Monday at 10 to send the report", "every 30 minutes
to drink water" (5 minutes at the shortest). Once you open its envelope it
moves on to its next time; "cancel my reminders" stops it. A running timer
shows a countdown above the pet (in the corner of the face window), with
"+1" and so on when more run; hover it to see each one. While a
full-screen window is up, such as a film or a presentation, a reminder that
comes due waits and arrives as soon as the window is gone. Only the pet
sees full-screen windows, so with the face window alone reminders arrive
as before.

**Notes and quiet time without a model.** "Take a note: call Sam about the
GPU", "note that the boiler code is 4411" and "save this as a note" (the
bot's last answer) are saved by AlwaysBot itself as a note of their own in
the `AlwaysBot/Notes` folder of the first notes folder that allows writing
(see [Memory](memory.md)). "Mute until 3", "do not disturb until 3pm", "be
quiet for an hour" switch do-not-disturb on until then (24 hours at most);
"mute" or "do not disturb" alone keep it on until you say "unmute" or "you
can talk again". This is the same do-not-disturb as `alwaysbot dnd` and the
moon button; it does not close the microphone. The same sentences work in `alwaysbot chat`, the
terminal face and `alwaysbot listen`; reminders are only set by the desktop
app.

It keeps the face it has in the window, so its moods show while it roams:
surprised while it falls, excited while you hold it, happy when it lands a
trick. Ask it to dance and it does an eight-second routine with music notes;
spin, bounce, wiggle and wink work with the whole body too. Characters also
have signature moves of their own: the robot boots up, waves and scans the
room, Ferris pinches and shuffles, the cat pounces and stretches. Ask for
one ("give me a wave"), type `/move wave` (or just `/move` for any), and the
pet shows them off now and then by itself and when its mood fits. You can
always tell what the bot is doing at a glance: sound arcs appear at both
sides of the pet's face while it listens and three dots bounce by its head
while it works on an answer, whatever the character. Every character also
shows it with its whole body: a hand goes up to its ear while it listens,
it gestures while it speaks, it taps its chin while it works. The Orb from the character store turns mint and
spreads its ring when it listens, pink and pulsing when it speaks, and amber
with three small orbs circling it while it works on an answer. It has no
legs and hovers instead. The chat opens
above the pet, or below it when the pet is near the top of the screen, and
stays open until you close it or click the pet again. Drag the small handle
on the chat's free edge (the top when the chat is above the pet, the bottom
when it is below) to make it taller or shorter, up to the edge of the screen;
double-click the handle for the usual size. The height is remembered in
`pet-chat-height` in AlwaysBot's folder. The pet's chat is light or dark and
takes the accent color like the window does (see
[Light, dark and the accent color](desktop.md#light-dark-and-the-accent-color)).

How big it is is up to you too: small, medium or large under "Size" on the
settings window's Pet tab (or `pet_size = "small"`, `"medium"` or `"large"`
under `[bot]`). Medium is the character's own size; small is three quarters
of it and large half as big again. Everything about the pet grows with it:
its parts and poses, the room for its speech bubble, its parachute, and how
fast it walks, climbs and runs, so a large pet does not crawl. Falling and
being thrown go at the same speed at every size.

How active it is is up to you: the "How active" slider on the settings
window's Pet tab (or `pet_activity = 1` to `5` under `[bot]` in the
configuration) goes from calm, which mostly sits and naps, to lively, which
roams, climbs and now and then shows off a trick on its own. The middle is
the default. A calmer pet also costs less CPU, since a pet that sits still
needs no drawing.

Left to itself, it has a few surprises. Now and then it shoots a line up to
the top of the screen, swings across, smacks flat into the far side and
slides down it, looking dazed once it is down (say "Tarzan" or "do a swing"
to ask for it). A big drop can end in a proud ta-da pose, a window dragged
about fast with the pet on it is a fun ride, and on an empty desktop it runs
laps. The livelier the pet, the more often these happen; the calmest pet
never swings.

The rope swing has company. When nothing else is going on, the pet now and
then picks whichever of these fits where it is:

- **Flag on the top step.** Where windows form steps, it hops up them one
  after another and plants a little flag on the highest, with a ta-da. The
  flag stays while the pet is near it. Ask with "plant a flag" or "climb the
  stairs".
- **Cannon.** A cannon rolls in behind it, it hops into the mouth, the fuse
  burns, and it is fired across the screen in a puff of smoke, landing with
  a ta-da. Ask with "human cannonball" or "fire the cannon".
- **Zip line.** From a window top with a lower window across from it, it
  plants a pole, flings a line to the other window and slides down it on a
  handle. Ask with "do a zip line".
- **Balloon ride.** It blows up a balloon and floats up past the windows
  until the balloon pops near the top; the parachute brings it down. Ask
  with "balloon ride" or "up, up and away".

Very rarely, another character you have (any you picked up from the store
or made, and the built-in ones) walks in along the bottom of the screen,
the two wave to each other, and the visitor walks off again. It only
happens while the pet is on the bottom of the screen; open the chat and the
visitor heads off at once. Ask with "invite a friend". Switching desktops
never plays any of this: a desktop switch is always instant.

The rope swing, these four, the laps and a visit only start on their own
when nobody is using the desktop: no key pressed and the mouse not moved
for 30 seconds, and no music, video or other sound playing (even with the
dance and watch settings off). Come back mid-stunt and the stunt under way
finishes, one the pet was walking up to is dropped, and a visitor heads off.
Asked for, any of them runs at once. The desktop says when you are away
without AlwaysBot seeing a single key: on Wayland through the compositor's
idle notices (`ext-idle-notify`, which Hyprland and Sway have), on X11
through the screen saver extension. Where the desktop has neither, the pet
goes by the music and video alone. None of them start on their own while
you talk with the pet, either, or while the computer works hard. Every prop (the cannon, the
line and its poles, the balloon, the flag) is
drawn by AlwaysBot itself, so every character, from the store too, does
them at any size. Asked for one where it does not fit (no steps, no lower window across), the pet bounces instead.

Two more are yours to set off, and they are separate from each other:

- **Parachute.** Carry the pet up near the top of the screen and let go
  without flinging it. Now and then, instead of dropping, it pulls a cord,
  a striped parachute blooms over its head and it floats down, swaying a
  little, onto the floor or a window. It folds the parachute away once it
  lands. Every character gets the same parachute; packs need nothing for
  it.
- **Throw.** Let go while you are still moving the mouse and the pet flies
  on the way you threw it, bouncing off the top of the screen. Thrown hard
  into a side of the screen, it smacks into it flat, the way the rope swing
  ends, then slides down the side or peels off and drops, and looks dazed
  for a moment once it is down. A gentle throw just bounces off the side.
  A much harder, sideways flick is a [touch command](#touch-commands)
  instead: it hides at that side.
- **Dizzy.** Shake the pet back and forth while you carry it and its eyes
  turn to spirals; once it is down it wobbles about on its feet for a few
  seconds with little stars going round its head. While the bot answers,
  talks or listens, the same shake [stops it](#touch-commands) instead.
- **Knock on the glass.** Once in a long while (at the middle activity
  setting, roughly once a quarter of an hour) it leans up to the
  screen from the inside and bonks the glass with its head, three times.
  A smudge shows where it hit and fades while it rubs its head. It knocks
  with its head, not a hand, so it reads the same on characters with small
  hands or none.

Asking in the chat, or out loud, shows each one on demand (with "Easter eggs
in the chat" on): "get dizzy", "knock on the glass" or "knock knock", and
"are you sweating?" for the sweating below.

During the swing, the cannon, the zip line, the balloon ride and a visit,
and on the way down under the parachute, the pet's window
briefly covers the part of the screen the pet moves through and holds still
there, which keeps the motion smooth. That costs more CPU than walking for
those few seconds; clicks still go through everywhere but on the pet.

These extras come in two groups you can switch off on the settings window's
Pet tab, or under `[bot]` in the configuration:

| Group | What it covers | Setting |
|---|---|---|
| Always on | Walking, climbing, falling, sitting, napping, being carried | none |
| Little surprises | Ta-da after a big drop, a fast ride on a window, laps on an empty desktop, tricks of its own, the parachute, getting dizzy, knocking on the glass | `pet_surprises = false` |
| Big stunts | Swinging across the screen on a rope, the flag on the top step, the cannon, the zip line, the balloon ride, throwing the pet into a side | `pet_stunts = false` |
| Visitors | Very rarely, another of your characters drops by to wave | `pet_visitors = false` |
| Puff of smoke | Appearing in a puff when the pet starts, vanishing in one when you quit | `pet_puff = false` |
| Sweating | Sweating, fanning itself and panting while the computer works hard (below) | `pet_sweat = false` |

How often the extras that are on happen is up to the activity slider. The
"Easter eggs in the chat" switch (`easter_eggs`) is separate: it covers the
playful requests the bot answers itself, such as "flip a coin". Asking for a
swing with stunts off gets a bounce instead. With stunts off, a pet you
let go of drops straight down however fast the mouse moved. How often the
parachute opens goes with the activity slider; the throw happens every time
you throw. In do-not-disturb the pet never knocks on the glass and shows no
sweating; over a full-screen window it keeps out of sight as always.

## Headphones and sleep mask

The pet shows at a glance when it cannot hear you or should not bother you:
it wears headphones while the microphone is off (you muted it, or a call
muted it) and a sleep mask while do-not-disturb is on. During
do-not-disturb it usually naps with the mask over its eyes; when it wakes
to answer you or walks about, the mask sits pushed up on its forehead, so
it never looks like it is sleepwalking. AlwaysBot draws both for every
character, fitted to the part that carries its face, so characters from the
store wear them too. The tray icon shows the same
([Desktop face](desktop.md)).

<p align="center">
  <img src="images/pet-gear.png" width="760" alt="Characters plain, with headphones while the microphone is off, with a sleep mask during do-not-disturb (over the eyes asleep, pushed up while walking), and with both">
</p>

## Touch commands

You can tell the pet a few things with the mouse instead of words:

| Gesture | What it does |
| --- | --- |
| Stroke it: move the pointer back and forth over it, no button down | It glows and sways, purring. Nothing is sent anywhere. |
| Poke it: a quick click on its body | It opens its newest envelope. With none, it says in the chat what it is doing when it is busy, asleep or in do-not-disturb, and the chat opens as with any click. |
| Shake it while carrying it, while it answers, talks or listens | Stop, like the stop button: the speech and the reply on its way are cut off. It flinches instead of getting dizzy. With nothing to stop, a shake still makes it dizzy. |
| Flick it: let go while moving fast sideways (about 1600 pixels a second or more) | It zips to that side of the screen and hides there, peeking out, with do-not-disturb on. |
| Tuck it in: set it down gently in a bottom corner of the screen | Do-not-disturb on; it curls up and sleeps there. |
| Drop a file or text on it | It catches it and offers what it can do (see "Hand it things" above). |

The thresholds are set so that ordinary handling does not trigger them: a
pointer passing over the pet is no stroke (it takes four turns back and
forth within a couple of seconds), a slow press is an ordinary click, a
shake needs five quick swings, and an ordinary throw, even one that smacks
into the side of the screen, is still a throw. Only a flick far faster than
that hides it, and only a pet set down slowly with its feet in a bottom
corner, within its own width of the side, is tucked in.

A hidden or tucked-in pet comes out when you pick it up, open its chat,
talk to it, or turn do-not-disturb off. Do-not-disturb goes off again with
it, unless it was already on before you put the pet away.

Turn the gestures off with **Touch commands** in Settings (the Pet tab) or
`pet_gestures = false` under `[bot]`. Then clicks, shakes and throws do what
they did before.

Pointer input in pet mode is only tested on X11 so far; on Hyprland and
other Wayland desktops strokes, flicks and corners are untested. Set
`ALWAYSBOT_PET_DEBUG=1` to see on the terminal what the pet recognizes.

## Sweating when the computer works hard

When the processor stays busy (85% or more), memory is nearly full (90%)
or swap is heavily used (half or more) for half a minute, sweat drops run
down by the pet's face, its cheeks flush, it fans itself with a paper fan
and walks slower. When it gets close to full (97% processor, 96% memory or
80% swap) for half a minute, it sits down and pants. Once everything has
been back under 70% processor, 85% memory and 40% swap for 15 seconds, it
wipes its brow and carries on. The gap between the two marks keeps it from
flickering on and off.

It does not sweat the whole time the load lasts. It sweats (or pants) in
bouts of 15 to 25 seconds, wipes its brow, and goes back to what it usually
does for a while before the next bout. How long that pause is goes with the
activity slider:

| Activity | Pause between bouts |
|---|---|
| 1 (calmest) | 1.5 to 2.5 minutes |
| 2 | 1 to 2 minutes |
| 3 (middle) | 45 to 90 seconds |
| 4 | 35 to 70 seconds |
| 5 (liveliest) | 25 to 50 seconds |

The first bout starts as soon as the load counts as high. Until the load is
gone it leaves out the big stunts, laps, knocks and visitors, also between
bouts. Every character gets the same drops, fan and cloth, drawn by
AlwaysBot; the robot's antenna bulb also glows hot and Ferris goes a deeper
red.

What is read, and nothing more: every five seconds, while the pet is out
and this is on, the desktop app reads two totals files on this computer,
`/proc/stat` (how much of the processor time was busy) and `/proc/meminfo`
(how much memory and swap is in use). No process names or anything else
about your programs, nothing is written down, and nothing goes to the
brain or anywhere else. Switch it off on the Pet tab ("Sweat when the
computer works hard") or with `pet_sweat = false` under `[bot]`.
`ALWAYSBOT_PET_DEBUG=1` prints the totals each time the pet's mood about
them changes.

### Coming and going

Like a magician's act, the pet appears in a puff of smoke when it starts (or
when you switch to pet mode) and vanishes in one when you quit, from the tray
menu or with `alwaysbot-desktop --quit`. The smoke bursts out, the pet
shrinks away inside it, a few sparkles flash and the smoke clears to nothing.
Every character gets the same puff at every size, built-in or your own; packs
need nothing for it.

The pet stands still while the smoke clears, under a second; you can click or
pick it up at any time. Quitting waits for the puff, at most a little over a
second, while the bot saves the chat as it always did. Only a quit you ask for
waits: if the app is killed or you log out, it ends at once. With reduced
motion on in your desktop's settings, or `pet_puff = false`, the pet simply
shows and goes.

## Music and video

The pet notices when music or a video plays on your computer (Linux, desktop
app):

- **Music:** now and then it dances along: mostly its dance, sometimes a
  bounce or a wiggle, or one of its character's own moves. It is mixed in
  with what it usually does and never all the time. Its first dance comes
  a few seconds after the music starts, even if it was sitting or napping,
  then it rests from dancing for 20 to 45 seconds (a livelier pet rests
  less, a calmer one more) before the next. At the middle activity setting
  that comes to about two dances a minute and under a fifth of its time.
  When the music stops, so does the dance.
- **Video:** it settles down to watch: mostly sitting, now and then
  standing or taking a few steps, with no stunts or tricks. Over a
  full-screen window, a film or a game, it keeps out of sight as always.

Switch either off on the Pet tab ("Music and video"), or under `[bot]`
with `pet_music = false` and `pet_video = false`. How music and video are
told apart, and what is read to find out, is in
[the voice page](voice.md#music-and-video).

## Notifications

With **Notice desktop notifications** on (Privacy tab, off by default), the
pet twitches its ears and glances up when a desktop notification comes,
without a word. "What was that?" reads the newest one; while you are busy
they are held and come as one envelope later. See
[Clipboard, screen and notifications](context.md#noticing-notifications).
## Monitors and workspaces

On Hyprland the pet can follow you between monitors and keep to one
workspace. Set it under "Where it lives" on the settings window's Pet tab,
or under `[pet]` in the configuration:

| Setting | What it does |
|---|---|
| `monitor = "follow"` (the default) | It lives on the monitor you work on, the one with the focused window and the pointer. Switch to another monitor and it is simply there, standing on its floor: no animation and no wait, so desktop switches stay seamless. It does not move while you talk to it, carry it or it answers; it goes as soon as that is over. |
| `monitor = "primary"` | It stays on Hyprland's first monitor. |
| `monitor = "DP-1"` | It stays on that monitor (`hyprctl monitors` lists the names). While that monitor is unplugged it stays where it is, and goes back when it is plugged in again. |
| `workspace = "follow"` (the default) | It shows on whichever workspace you switch to, as before. |
| `workspace = "stay"` | It lives on the workspace it started on and keeps out of sight while another workspace is shown on its monitor. Move that workspace to another monitor and the pet goes along. |

When its monitor is unplugged, the pet goes at once to one that is there.
Moving between monitors and workspaces never plays a puff of smoke or any
other animation. Turning pet mode off and on again starts it on the
monitor and workspace you are on now.

Elsewhere (Sway, KDE Plasma, X11) the pet stays on the monitor the desktop
put it on when it started, and shows on every workspace there; these two
settings change nothing.

## Setting it up on Ubuntu with Hyprland

```sh
sudo apt install libgtk-layer-shell0
```

Then start AlwaysBot and pick "Pet mode on/off" in the tray menu. Built from
source, that is:

```sh
cargo run --release -p alwaysbot-desktop
./target/release/alwaysbot-desktop --toggle-pet    # from another terminal, or use the tray menu
```

With `alwaysbot-desktop` on your `PATH`, a key bind in `hyprland.conf` sends
it out and calls it back:

```ini
bind = SUPER, P, exec, alwaysbot-desktop --toggle-pet
```

Where windows are comes from Hyprland, Sway or X11; anywhere else the pet
keeps to the floor and the screen's sides. On Wayland it needs the
layer-shell protocol (Hyprland, Sway, KDE Plasma; not GNOME) and the
`gtk-layer-shell` library (Debian/Ubuntu `libgtk-layer-shell0`, Arch
`gtk-layer-shell`); without them the face stays in its window and says why.
On Hyprland the pet is a layer surface with the namespace `alwaysbot-pet`,
so `layerrule`s can match it; window rules do not. On X11 it needs a
compositor for the see-through parts.

While you carry the pet its window covers the whole screen, so the pet
stays exactly under the pointer. If the desktop does not let the window
grow, the terminal says so once and the pet is carried in a smaller window
that catches up with it instead. To see what the pet's window does while
you carry it, start the app with `ALWAYSBOT_PET_DEBUG=1`.

Without a graphics card doing the drawing the roaming pet costs about a third
of a CPU core, against about a fifth for the face in its window, so switch it
back when you need the power.

## Characters

The pet is the robot by default; choose another look in the settings window
(the "Pet" tab, with a moving preview) or with `alwaysbot character use ferris`.
Characters other people made are in the
[character store](https://characters.alwaysbot.org/), where you can see
them move.
AlwaysBot ships with three: the robot; Ferris, the Rust crab, who walks
sideways and snips its claws; and a black kitten (`alwaysbot character use
cat`) who twitches its ears and swishes its tail. All three show every mood
with their whole body as well as the face: they droop when sad, jump when
surprised, tilt their heads when puzzled and blush when pleased.
`alwaysbot character list` shows them all.

### More from the character store

Characters other people made are in the
[character store](https://characters.alwaysbot.org/), where you can see them
move. To add one, press **Get more characters…** in the settings window's
Pet tab, then **Show** to try one in the preview and **Add** to keep it. The
list shows six at a time, newest first, popular first or from A to Z, and
**Find** narrows it by name or description. Or from a terminal:

```sh
alwaysbot character browse           # what the store has
alwaysbot character browse --sort popular
alwaysbot character add <name>       # shows who made it, asks, then adds it
alwaysbot character add <name> --use # and makes it the pet
alwaysbot character remove <name>    # removes one that came from the store
```

AlwaysBot goes online for the store only when you do one of these, and never
adds or updates a character by itself; `browse` and the settings window say
when a newer version of one you added is in the store, and adding it again
updates it. The list and the files come only from the store's repository on
GitHub over HTTPS. Every file must match the size and SHA-256 in the list,
and the character passes the same checks as one you make yourself before it
is written to your characters folder. A character of your own with the same
name is never replaced, and `remove` touches only characters that came from
the store.

"Popular" puts the store maintainers' featured picks first, then the
characters with the most votes. A vote is a thumbs-up on the character's
vote issue on GitHub, linked from its card in the
[gallery](https://characters.alwaysbot.org/); the store's own workflow counts
them once a day and writes the numbers into its list
([how votes work](https://github.com/jaschadub/alwaysbot-characters/blob/main/CONTRIBUTING.md#votes-and-the-popular-order)).
AlwaysBot only reads those numbers from the list it already downloads; it
never counts, sends or reports which characters you add.

<p align="center">
  <img src="images/pet-poses.png" width="900" alt="The robot in the dark look, Ferris in the light look and the kitten in the dark look, each standing, walking, falling, climbing, sitting, sleeping, being held and performing">
</p>

<p align="center">
  <img src="images/cat-moods.png" width="900" alt="The kitten in the dark and light looks: calm, happy, excited, sad, angry, surprised, confused, sleepy, asleep, listening and thinking">
</p>

<p align="center">
  <img src="images/character-picker.png" width="360" alt="The Pet tab of the settings window with the cat chosen, a moving preview of the kitten and who made it">
</p>

Make your own: a character pack is a folder with a `character.toml` and a few
pictures, one per moving part (body, arms or claws, legs, ears, a tail). AlwaysBot moves
the parts and draws the bot's face onto the body, so every mood and trick
works. Put it in the folder `alwaysbot character folder` prints;
`alwaysbot character check <folder>` checks it and
`alwaysbot character preview <folder>` writes a page that shows it moving.
Beside `character.toml`, a pack gives its character its own looks while
the bot listens, speaks and works in `states.toml` (it can also let a
character without legs hover), and its own moves and walking speed in
`moves.toml`, and what it says as it starts one of those moves in
`lines.toml` (without it, a neutral line).
[characters/SKILL.md](https://github.com/jaschadub/AlwaysBot/blob/main/characters/SKILL.md) is the step-by-step guide (a
coding agent can follow it to make a pack from a picture), and
the [character store](https://github.com/jaschadub/alwaysbot-characters/blob/main/CONTRIBUTING.md) says how to share one. Packs
are pictures and settings only; nothing in one is ever run.
