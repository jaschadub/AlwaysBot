---
name: alwaysbot-character
description: Make a character pack for AlwaysBot's desktop pet from a reference image or a description. Use when asked to create, draw, port or fix an AlwaysBot character or pet look.
---

# Making an AlwaysBot character pack

A character pack is how AlwaysBot's pet looks when it roams the desktop. You
draw the body as a few separate parts; AlwaysBot moves them, and draws the
bot's own face (eyes and mouth, with every mood) onto the part you choose.
You never write animation code, CSS or scripts: a pack is a manifest and
pictures, nothing else. A character can also have signature moves of its
own, such as a kick (step 6), written as plain numbers in `moves.toml`,
with words of its own to announce them in `lines.toml`,
and it must have a look of its own while the bot listens, speaks and works
(step 7).

Work through the steps in order. Check and look at the result after every
change; a pack that passes its checks can still look wrong.

## 1. Understand the character

From the reference image or description, decide:

- **Its outline at rest**, standing on the ground, as seen from the front.
- **Which parts move.** Split it into a body that carries the face plus
  limbs: arms, claws, legs, an antenna, ears, a tail. Fewer parts are better;
  four to eight is typical. Anything that does not move can be part of
  the body picture.
- **Where the face goes**: a flat, calm area of the body where two eyes
  and a mouth fit. If the reference has eyes, put the face where they are
  and leave them out of the drawing; AlwaysBot draws them.
- **What it belongs with**: a thing it lives in, carries or plays with
  (a locker, a tent, a ball) can come in as a prop for its sleep or for a
  short scene now and then (see "Props and scenes"). Draw it apart from
  the body.
- **How it moves**: does it turn round when it walks the other way
  (`mirror = true`), or walk sideways like a crab (`mirror = false`)? Does
  it sit with legs forward (`sit = "legs-forward"`) or crouch
  (`sit = "crouch"`)?

License first: only use art the user made, or art released under a license
that allows copying and changing it (CC0, CC BY, Apache-2.0, MIT and
similar). Record the author, the license and the `source` address. Do not
make packs of logos or characters owned by someone else without permission.
A new drawing "in the style of" a character is still that character.

## 2. Pick the size

`width` and `height` are the pet's box in screen pixels, 24 to 160 each.
The feet stand on the middle of the bottom edge. The robot is 76 x 104,
Ferris the crab 112 x 72 and the cat 92 x 100; stay near that scale so the pet is not much
bigger than an icon. Every position below is in these pixels, from the
box's top left.

## 3. Choose roles

Each part has a role, and the role decides how it moves:

| Role | Moves like this |
|---|---|
| `head` | Bobs while walking, tilts when climbing or asleep. Usually carries the face. Never mirrored, so text and eyes stay the right way round. |
| `antenna` | Sits on the head, wobbles in the dance. Never mirrored. |
| `torso`, `neck`, `extra` | Move with the body. |
| `tail` | Moves with the body and shows the mood: sways while standing, swishes while walking, wags when happy or dancing, lashes when angry, droops when sad, curls down while asleep. Draw it rising from its pivot. |
| `ear` | Put inside the head with `parent`; drawn behind the head so the head covers its base. Twitches now and then, perks up when listening or surprised, droops when sad or sleepy, flattens when angry, wiggles in the dance. Give it a `side`: ears turn outwards. |
| `arm` | Hangs down from its pivot. Swings while walking, goes up when falling or carried, waves, climbs hand over hand, dances. |
| `claw` | Held up from its pivot: draw it pointing up. Snips while walking, snaps when carried, waves and dances. |
| `leg` | Hangs down from its pivot. Swings while walking, flails when falling, folds when sitting. |
| `foot` | Put inside a leg with `parent` so it moves with it. |
| `light` | A small light that breathes while asleep. |
| `bulb` | A glowing tip, such as an antenna's (use `fill = "eye"` and `glow = true`). |
| `cheek` | Shown only when the bot is happy, excited or performing. |

While the pet stands still, the body shows its mood as well as the face: the
head droops when sad, tilts when confused or thinking and nods when sleepy;
the pet jumps when surprised, hops when excited and trembles when angry;
arms lift in surprise, claws droop, snap or wave. Every pack gets this from
its roles, so give each moving piece the role that fits it.

Give limbs a `side` (`left` or `right`; the pet's left is on the left of
the screen when it faces you). The right side moves half a step after the
left. Several legs on one side can ripple with `phase` (0 to 1, a share of
a step).

## 4. Draw the parts

One picture per part, sized to the part's box, transparent around it.

- **SVG is best**: small, sharp at any size, easy to edit. Use plain
  shapes (`path`, `circle`, `ellipse`, `rect`, `polygon`, `g`) with fills
  and strokes, a `viewBox`, and colors as `#rrggbb`. Gradients are fine
  when they are defined in the same file and used as `url(#id)`.
- **Not allowed in SVG** (the check refuses the pack): `<script>`, `on...`
  event attributes, `<foreignObject>`, `<image>` or `href` pointing at any
  file or address, `url(...)` other than `url(#id)`, `<!DOCTYPE>`,
  `<!ENTITY>`, `@import`, `<a>`, `<iframe>`, `<object>`, `<embed>`.
- PNG and WebP work too: at most 1024 pixels a side; draw them at two or
  three times the part's size so they stay sharp.
- Each file at most 256 KB, the whole pack at most 1 MB. File names:
  lowercase letters, digits, `-` and `_`, ending in `.svg`, `.png` or
  `.webp`, directly in the pack folder.
- Draw limbs in their rest pose with the joint at the end where they
  attach: an arm or leg hangs straight down from the top, a claw points up
  from the bottom. AlwaysBot rotates them around the `pivot` you give.
- One drawing can serve both sides: draw the right one and use
  `flip = true` on the left part.
- Simple shapes in a block color (the robot needs no pictures at all, just
  `fill` and `radius`) read best at pet size. Use a darker shade for parts
  further back.
- The face is drawn over the body: leave its area free of eyes, mouths or
  detail.

## 5. Write `character.toml`

```toml
format = 1                      # always 1
name = "Ferris"                 # up to 32 characters, shown in the picker
description = "One line on what it is."   # optional, up to 200
author = "Who drew it"
license = "CC0-1.0"             # SPDX name of the art's license
source = "https://..."          # optional: where the original art is from
width = 112                     # the pet's box, 24 to 160
height = 72
mirror = false                  # turn round when walking left (default true)
sit = "crouch"                  # or "legs-forward" (default)
crouch = 7                      # optional: pixels a crouching pet sinks

[colors]                        # optional named colors for `fill`
shell = "#16181f"
accent = "#f74c00"              # optional: the chat's color (see below)
[colors.light]                  # optional: other values on light desktops
shell = "#eef1f6"

[face]
part = "shell"                  # the part that carries the face
x = 15                          # face area, inside that part
y = 23
width = 54                      # the face keeps its 208 x 150 shape best
height = 39                     #   when width : height is about 1.39
screen = false                  # true: glowing eyes on a dark screen (robot)
eyes = "#000000"                # optional fixed eye color; else mood colors
eye_shape = "round"             # or "screen" (rounded rectangles, default)
glint = true                    # a white highlight in each eye
rest_eyes = "#8ad13f"           # optional calm eye color; moods still
                                #   color the eyes (ignored with `eyes`)
pupils = true                   # dark pupils ringed by the eye color
mouth = "#ff9fc4"               # optional fixed mouth color
mouth_shape = "cat"             # or "line" (default): the calm mouth

[[parts]]                       # listed back to front: later parts cover earlier ones
name = "leg-left"               # lowercase, unique
role = "leg"
side = "left"
image = "leg.svg"               # a picture, or instead:
# fill = "shell"                # a color: a name above, "#rrggbb" or "eye"
# radius = "4px"                # rounded corners for a fill: px or %, 1 to 4 values
flip = true                     # mirror the picture
x = 29                          # the part's box, in the pet's box
y = 49
width = 14
height = 23
pivot = [10, 2]                 # the point it turns around, in the part's box
phase = 0.5                     # optional, 0 to 1
# parent = "leg-left"           # put it inside an earlier part (feet in legs)
# shadow = true                 # soft shadow and thin edge, for dark bodies
# edge = true                   # only the thin edge
# glow = true                   # glows in the eyes' color
```

Order matters: draw what is behind first. Legs and claws usually come
before the body so it covers where they join. A `head` or `antenna` cannot
have a parent, and is always drawn over the other parts.

Dark parts vanish on dark desktops: give them `shadow = true` or
`edge = true` (on a picture the edge follows the drawing's outline), or a light version under `[colors.light]` and check both
looks.

**The chat's color.** A color named `accent` in `[colors]` is the
character's suggestion for the chat: users who keep "the character's
color" (the default) get their side of the chat, the buttons and the
face's resting glow in it. Pick the color the character is known by, such
as Ferris's orange. It is an ordinary named color (`#rrggbb`, and a part
may `fill` with it too), so versions of AlwaysBot from before accents load
the pack as before. You do not have to make it readable: AlwaysBot makes
light and dark tints from it that keep text at a contrast of at least
4.5:1, and leaves the amber "left this computer" label alone. An optional
`accent` under `[colors.light]` is used as the starting point on light
desktops. Without one, the character's color is AlwaysBot's teal.

## 6. Give it moves of its own (optional)

Every character does AlwaysBot's moves: walking, climbing, the dance and
the other tricks. A character can also have up to eight **signature moves**
that only it does, such as a karate kid's kick, and **traits** for how it
carries itself. They go in a second file beside the manifest,
`moves.toml`, so that versions of AlwaysBot from before moves still load
the pack (they ignore that file). `character.toml` stays as it is.

```toml
# moves.toml
[traits]                        # optional
walk_speed = 0.4                # share of the usual walking speed, 0.25 to 2
show_off = 1.5                  # how often it shows off on its own, 0 to 3

[[moves]]
name = "kick"                   # lowercase letters, digits, dashes; not a
                                #   built-in trick (spin, dance, ...)
seconds = 1.3                   # 0.3 to 6
idle = true                     # may do it on its own (default true)
moods = ["excited"]             # also when the bot turns this mood (up to 4)

[[moves.poses]]                 # in time order, up to 16
at = 0.36                       # when: 0 is the move's start, 1 its end
ease = "in"                     # how it gets here: in-out (default), in,
                                #   out, linear or snap
body = { turn = -15, move = [-7, -3] }      # the whole character, about its feet
parts.leg-right = { turn = -100, scale = [1, 1.12] }
parts.arm-right = { turn = 25 }
```

How poses work:

- A pose says where things are at its `at`; AlwaysBot eases from pose to
  pose. **A part a pose leaves out is at rest in that pose**, and every move
  starts and ends at rest, so to hold a position, repeat it in the next pose.
- `turn` is degrees about the part's `pivot`, clockwise for a character
  facing right: a leg that hangs down swings **forward with a negative
  turn**, an arm comes up in front with about -90. `move` is pixels
  `[right, down]`; `scale` is `[wide, tall]`, where 1 is its own size and
  -1 its mirror image (going 1, -1, 1 on `body` looks like a spin on the
  spot).
- A part that sits on top of another without being inside it (the robot's
  antenna on its head) does not follow when that part turns: move it along
  with it, or turn the head only a little. The same goes for arms on a
  torso that bends: turn them as far as the torso and move them to where
  its shoulders end up, or they look as if they come off. Everything is drawn for a character facing right; AlwaysBot
  mirrors it when the character faces left.
- Limits: `body` turns up to 720 degrees either way and shifts up to 80 to
  either side, 100 up and 10 down; a part turns up to 360 and shifts up to
  60. Scale is -2.5 to 2.5. The character stays in its window.
- The turn goes about each part's pivot, so put pivots at the joints: hips
  for legs, shoulders for arms, the waist (bottom middle) of a torso that
  should bow. A limb that kicks or punches across the body reads better
  drawn after the body.

The pet does a move when the user asks (`/move kick` in the chat, or just
"do your kick": the bot is told its character's moves and asks with the tag
`[trick: kick]`), now and then on its own when `idle` is on, and when the
bot's mood turns to one in `moods` (at most every 20 seconds). Moods are
neutral, happy, excited, sad, angry, surprised, confused and sleepy. Keep
moves short and friendly: a karate kick into the air is fine, anything
aimed at someone is not.

### What it says as it starts a move (optional)

When the user asks for one of its own moves, the bot announces it with a
short line. Without lines of its own a character says something neutral,
such as "Watch this! My kick.". Give it words that fit, in a fourth file,
`lines.toml`, which versions of AlwaysBot from before lines ignore:

```toml
# lines.toml
move = [                        # up to 8; one is picked at random
  "Hi-yah! My {move}.",         # {move} becomes the move's name
  "Kiai! My {move}!",
]
```

Each line is at most 80 characters of plain text: no brackets, angle
brackets, backticks or braces other than `{move}`. Lines are spoken aloud
as well as shown, so keep them short, in the character's own voice.

### Its Info Sheet (optional)

Long answers open on the Info Sheet. A character can pick the sheet's
style that suits it, in `sheet.toml`, which versions of AlwaysBot from
before sheet styles ignore:

```toml
# sheet.toml
style = "parchment"   # plain, paper, terminal, parchment or scroll
```

`plain` is a clean card, `paper` rolled paper, `terminal` a terminal
window, `parchment` an old letter with a wax seal and `scroll` a hanging
scroll with wooden rods. Without the file the sheet is plain. The sheet
also takes the character's accent color. Users can pick another style in
the settings, so the choice is only the character's default.

### Props and scenes (optional)

A character can bring things into the scene for a moment: a locker it
climbs into to sleep, a tent it zips shut, a ball it bats about while
nobody is at the computer. Props and the short **scenes** it plays with
them go in `props.toml`, which versions of AlwaysBot from before props
ignore (the character then simply has no scenes there).

```toml
# props.toml
[[props]]                       # up to 8, listed back to front like parts
name = "locker"                 # lowercase, not the name of a part
image = "locker.svg"            # a picture in the pack folder
layer = "back"                  # behind the character, or "front" (default)
x = -6                          # its box, in the pet's box: it may reach 100
y = -32                         #   past the sides, 120 above the top and 10
width = 96                      #   below the feet (the pet window's room)
height = 124
# pivot = [48, 62]              # what it turns about; its middle by default
# parent = "locker"             # sit inside an earlier prop and move with it
# flip = true                   # mirror the picture

[[props]]
name = "door"
image = "door.svg"
x = 1
y = -25
width = 82
height = 112
pivot = [0, 56]                 # the hinge

[[scenes]]                      # up to 6
name = "locker-nap"             # like a move's name; not one of its moves
when = "sleep"                  # "sleep" or "idle"
seconds = 3.4                   # sleep: settling in; idle: all of it (0.3 to 10)
wake_seconds = 1.8              # sleep only: coming out (default: seconds)
props = ["locker", "door"]      # the props that show (with props inside them)

[[scenes.poses]]                # as in moves.toml; parts may name props too
at = 0
parts.locker = { move = [-150, 0] }          # slides in from the side
parts.door = { move = [-150, 0], scale = [-0.62, 1] }   # swung open

[[scenes.poses]]
at = 1                          # a sleep scene ends with a pose at 1
body = { move = [0, -8], scale = [0.84, 0.84] }         # inside, door shut

[scenes.sleeping]               # sleep only: a loop while it sleeps
seconds = 6
[[scenes.sleeping.poses]]
at = 0.3
parts.door = { scale = [1, 0.98] }
```

How scenes play:

- **sleep**: when the pet falls asleep the props show, the poses play once
  and the last one holds for as long as it sleeps. The `sleeping` loop then
  takes over the parts and props it names (eyes blinking in a vent, a "z"
  drifting up); give each of them its held shift where it should keep it.
  When the pet wakes, the poses play backward over `wake_seconds` and the
  props go; the pet stays put until it is out. A pack has at most one.
- **idle**: like a move, but with props, and it starts by itself only while
  nobody uses the computer and nothing plays (never as a dance to music).
  The user can ask for it like a move (`/move hide-and-seek`). The props
  show for the scene, then go.
- Props fade in at the start and out at the end by themselves; to have one
  slide or drop in, start it moved away or scaled to 0. A prop left out of
  a pose is at rest in it, just like a part, so repeat what should hold.
  A prop can be shifted up to 160 pixels either way; parts and the body
  keep the limits of moves.
- Props turn with the pet: facing left, the scene is the mirror image.
- Prop pictures follow the rules for parts (section 4) and count toward the
  pack's size. A prop no scene shows is refused.
- Keep scenes short and calm. Nothing may be tied to switching desktops.

The Blobby pack in the character store is a worked example: its locker,
door, the eyes in the vent and a sleepy "z" are all props.

### Music and films (optional)

Every character dances to music, sways between dances and gets a bag of
popcorn beside it for a film. `media.toml` makes that its own. Versions of
AlwaysBot from before it ignore the file.

```toml
# media.toml
restless = true      # wanders off during a film; most sit through it
popcorn = false      # it brings a snack of its own instead

[[props]]            # as in props.toml, but they show only here
name = "bowl"
image = "bowl.svg"
x = 84
y = 80
width = 24
height = 20

[music]              # played in bouts of 5 to 9 seconds, between dances
seconds = 1.6        # one round, 0.4 to 8 seconds
[[music.poses]]
at = 0.5
parts.head = { turn = 6 }

[video]              # shows while it sits and watches
props = ["bowl"]
seconds = 2.0        # the loop plays for a few seconds now and then
[[video.poses]]
at = 0.4
parts.arm-right = { turn = -55 }   # AlwaysBot's popcorn is on this side
```

- Poses are those of moves and may name the props. They are added to how it
  sits, so give shifts from rest as usual.
- Prop places are not: a prop on a sitting character's head or body goes as
  many pixels lower as it sinks when it sits (8, or its `crouch`).
- No headphones: those mean "the microphone is off".
- Let it start and end at rest, or give matching poses at 0 and 1.
- Look at both in the preview page: `?act=sit&media=video` and
  `?act=stand&media=music`.

The robot (cardboard 3D glasses) and the cat (restless) are examples.

### Habits: open eyes and a helmet for stunts (optional)

`habits.toml` holds two small things. Versions of AlwaysBot from before it
ignore the file.

```toml
# habits.toml
open_eyes = true      # eyes stay open while happy or drowsy; it still
                      # blinks, and closes them to sleep

[stunts]              # worn for the helicopter backpack, cannon, zip line,
seconds = 1.3         # balloon and rope; the stunt waits this long (0.3 to 3)
hide = ["helmet-held"]   # parts out of sight meanwhile

[[stunts.wear]]       # 1 to 4 things
name = "helmet-on"
image = "helmet-open.svg"
part = "head"         # it sits on this part, over the face, and moves with it
x = -2                # its place when worn, in that part's box
y = -5
width = 68
height = 64

[[stunts.poses]]      # putting it on, as in moves.toml; ends at rest
at = 0
parts.helmet-on = { move = [0, -46] }
```

- Use `open_eyes` when narrow eyes look shut on a small drawn face.
- Leave the face clear: moods still show under a helmet.
- Taking it off plays the poses backward, once it is on its feet again.
- Look at it in the preview page: `?act=kit` and `?act=copter`.

## 7. Show what the bot is doing (required)

Someone glancing at the pet must know, without reading anything, whether
the bot is **listening**, **speaking** or **working** on an answer. Every
character needs a clear look for all three. AlwaysBot helps: it draws its
own signs beside every character (sound arcs at both sides of the face
while it listens, three bouncing dots by its head while it works, the
speech bubble and moving mouth while it speaks), and the face changes too.
That is the floor, not the look: the character's body has to show it as
well. The character store refuses a pack without all three, and
`alwaysbot character check` says which are missing. (A pack someone keeps
for themselves still loads without them, with AlwaysBot's signs only.)

What counts as clear, at the small pet size and in both looks:

- **The three differ in at least two ways at once**: motion plus shape, or
  motion plus color. A slight head tilt on its own is not enough.
- **Listening** leans in and holds still: the head tilts toward you, ears or
  antenna perk up, a hand goes up to the side of the head as if cupping an
  ear. Slow, calm loop (about 1.5 to 2 seconds).
- **Speaking** has a beat: the head bobs and a hand or claw gestures in a
  quick loop (about half a second), like someone talking with their hands.
- **Working** fidgets: the head tilts the other way, a hand taps the chin, a
  foot taps or the body rocks. Busy, but not frantic (about 1 second).
- Eye colors help where the eyes are colored already (a screen face, cat
  eyes): mint `#3ee6a8` for listening and amber `#ffb547` for working are
  what the built-in characters use, so the language stays the same across
  characters. Leave dark, drawn-on eyes alone.
- Big heads hide raised arms: raise them to the side, and check.
- Look at all three in the preview page before you call it done, at
  `?mood=listening`, with "talking" ticked, and at `?mood=thinking`.

The looks go in a third file beside the manifest, `states.toml`, which
versions of AlwaysBot from before state looks ignore. The same file can
also let a character without legs hover.

```toml
# states.toml
[float]                         # optional: it hovers instead of standing
bob = 4                         # pixels it drifts up and down, 0 to 12
seconds = 3.2                   # one drift up and down, 1 to 8
ground = ["shadow"]             # parts that stay on the ground (up to 4,
                                #   not inside another part)

[listening]                     # also [speaking] and [working]
seconds = 1.8                   # one round of the loop, 0.3 to 6
eyes = "#3ee6a8"                # optional: eye color (and glow) meanwhile
colors = { core = "#3ee6a8" }   # named colors from [colors], swapped meanwhile

[[listening.poses]]             # the loop: poses as in moves.toml
at = 0
parts.ring = { scale = [1.2, 0.6] }

[[listening.poses]]
at = 1
parts.ring = { scale = [1.2, 0.6] }
```

- **listening** is while the bot hears the user, **speaking** while its
  mouth moves (also when replies are only shown), **working** while it
  works on an answer: thinking, or running a tool. Not while it sleeps.
- The loop plays over and over for as long as the state lasts, then the
  character goes back to rest. Give it a pose at 0 and a matching one at 1
  so the loop has no seam; a part the poses leave out stays at rest. A
  signature move that starts meanwhile plays over the loop.
- `colors` swaps a named color for every part filled with it, in both
  looks; the change fades in. Pictures keep their colors, so draw what
  should change color as a `fill` part (with `radius` for round shapes)
  and put shading on top as a picture inside it.
- Make the three differ in more than one way at once (color, shape and
  motion), so they read even at the small size and out of the corner of an
  eye.
- A floating character is drawn clear of the ground inside its box; the
  `ground` parts (a soft shadow) stay at the bottom, shrink a little as it
  rises, and hide while it is carried, falls or climbs. It holds still in
  the air while it falls, is carried, thrown or asleep.
- The loops play the same whichever way the character faces; keep them
  symmetric or on parts that turn with it.

In the preview page, mood `listening` shows the listening look, "talking"
ticked shows speaking, and mood `thinking` shows working.

AlwaysBot also puts gear on every character, with nothing in the pack:
headphones while the microphone is off and a sleep mask while
do-not-disturb is on. The headphones sit on the part with the face (on the
part around it when the face is a screen or visor set in a bigger part, as
the Orb's), with the ear cups level with the eyes; the mask covers the eyes
in the face area and its strap crosses that part. A screen face is cut to
its screen, not the part around it, so the gear can reach past the part's
edges. Tick "Mic off" and "Do not disturb" in the preview page (or
`?muted=1&dnd=1&mood=asleep`) and check that they sit well: a face area
that matches where the eyes are drawn is all they need.

## 8. Check it

```sh
alwaysbot character check path/to/pack
```

It runs the same checks as loading and prints every problem with what to
change. Fix them all; it also lists files the manifest does not use, and
names its moves, scenes with props and state looks.

## 9. Look at it

```sh
alwaysbot character preview path/to/pack --out preview.html
```

Open the page in a browser. Pick each act (stand, walk, sit, sleep, fall,
climb, held, perform), moods and tricks (dance), in both looks, with "Show
the box" on to see the pet's box. With a headless browser, take still
pictures with a query, for example
`preview.html?act=walk&mood=happy&theme=light&at=250`, where `at` pauses
the animations that many milliseconds in. Walking is clearest at `at=10`
and `at=260`. The pack's own moves are at the end of the Trick list
(`preview.html?trick=kick&at=500`); the page plays them over and over, and
the settings window's preview plays each once after the usual acts. Scenes
with props come after the moves: an idle scene plays like a move, the sleep
scene plays in, holds and plays out (`preview.html?trick=locker-nap&at=3400`
shows it settled in). A pack with props gets a bigger stage so they fit.

Look for: parts that come apart at the joints when they swing (move the
pivot to the joint, or let the body cover it), a face that sits off the
body or covers detail, limbs that cross the wrong way, things that vanish
on one of the two backgrounds, and a pet that floats above or sinks below
the bottom edge of its box.

Compare with the reference, change, check and look again until it reads as
the character at a glance at its small size.

## 10. Use or share it

- Use it: copy the folder into the folder `alwaysbot character folder`
  prints, then `alwaysbot character use <folder-name>` or pick it in the
  settings window.
- Share it: send it to the character store,
  <https://github.com/jaschadub/alwaysbot-characters>, as a pull request
  that adds `packs/<folder-name>/`; its `CONTRIBUTING.md` has the rules.
  Add a `README.md` with the credits and license and a `preview.png`. Only
  original art under an open license (CC0-1.0, CC-BY-4.0, CC-BY-SA-4.0,
  Apache-2.0 or MIT), and no lookalikes of characters, mascots or logos
  that belong to someone else.
