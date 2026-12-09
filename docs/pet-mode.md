# Pet mode (experimental)

The face can also leave its window and roam the screen with a small body,
like the desktop pets of old: it walks along the bottom of the screen and
the tops of windows, steps off their ends and falls, climbs the sides of the
screen and of windows, rides along when you move the window it stands on,
sits, naps when the bot nods off, and keeps out of sight while something is
full screen. Click it to talk (it stops and turns to you, and its answers
show in a bubble above it); drag it to carry it somewhere else. Voice works
as with the window.

<p align="center">
  <img src="images/pet-dance.gif" width="720" alt="The robot, Ferris the crab and the black kitten doing their dance with music notes">
</p>

Switch it on and off from the tray ("Pet mode on/off"), with
`alwaysbot-desktop --toggle-pet`, or with the window button in the pet's
chat. The choice is remembered in `desktop-mode` in AlwaysBot's folder.

It keeps the face it has in the window, so its moods show while it roams:
surprised while it falls, excited while you hold it, happy when it lands a
trick. Ask it to dance and it does an eight-second routine with music notes;
spin, bounce, wiggle and wink work with the whole body too. Characters also
have signature moves of their own: the robot boots up, waves and scans the
room, Ferris pinches and shuffles, the cat pounces and stretches. Ask for
one ("give me a wave"), type `/move wave` (or just `/move` for any), and the
pet shows them off now and then by itself and when its mood fits. Some
characters also show with their whole body what the bot is doing, so you
can tell at a glance: the Orb from the character store turns mint and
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

During the swing the pet's window briefly covers the part of the screen it
swings across, so the swing costs more CPU than walking for those few
seconds; clicks still go through everywhere but on the pet.

These extras come in two groups you can switch off on the settings window's
Pet tab, or under `[bot]` in the configuration:

| Group | What it covers | Setting |
|---|---|---|
| Always on | Walking, climbing, falling, sitting, napping, being carried | none |
| Little surprises | Ta-da after a big drop, a fast ride on a window, laps on an empty desktop, tricks of its own, the parachute | `pet_surprises = false` |
| Big stunts | Swinging across the screen on a rope, throwing the pet into a side | `pet_stunts = false` |

How often the extras that are on happen is up to the activity slider. The
"Easter eggs in the chat" switch (`easter_eggs`) is separate: it covers the
playful requests the bot answers itself, such as "flip a coin". Asking for a
swing with stunts off gets a bounce instead. With stunts off, a pet you
let go of drops straight down however fast the mouse moved. How often the
parachute opens goes with the activity slider; the throw happens every time
you throw.

## Trying it on Ubuntu with Hyprland

```sh
sudo apt install libgtk-layer-shell0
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
back when you need the power. Pet mode is new: it has been tried on Sway and
X11 but not yet on Hyprland itself, and some behavior may still change.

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
move. To add one, press **Get more characters…** under "Pet" in the settings
window, then **Show** to try one in the preview and **Add** to keep it; or
from a terminal:

```sh
alwaysbot character browse           # what the store has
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
A pack can give its character its own moves and walking speed.
[characters/SKILL.md](https://github.com/jaschadub/AlwaysBot/blob/main/characters/SKILL.md) is the step-by-step guide (a
coding agent can follow it to make a pack from a picture), and
the [character store](https://github.com/jaschadub/alwaysbot-characters/blob/main/CONTRIBUTING.md) says how to share one. Packs
are pictures and settings only; nothing in one is ever run.
