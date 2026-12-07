---
name: alwaysbot-character
description: Make a character pack for AlwaysBot's desktop pet from a reference image or a description. Use when asked to create, draw, port or fix an AlwaysBot character or pet look.
---

# Making an AlwaysBot character pack

A character pack is how AlwaysBot's pet looks when it roams the desktop. You
draw the body as a few separate parts; AlwaysBot moves them, and draws the
bot's own face (eyes and mouth, with every mood) onto the part you choose.
You never write animation code, CSS or scripts: a pack is a manifest and
pictures, nothing else.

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
- **How it moves**: does it turn round when it walks the other way
  (`mirror = true`), or walk sideways like a crab (`mirror = false`)? Does
  it sit with legs forward (`sit = "legs-forward"`) or crouch
  (`sit = "crouch"`)?

Licence first: only use art the user made, or art released under a licence
that allows copying and changing it (CC0, CC BY, Apache-2.0, MIT and
similar). Record the author, the licence and the `source` address. Do not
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
  and strokes, a `viewBox`, and colours as `#rrggbb`. Gradients are fine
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
- Simple shapes in a block colour (the robot needs no pictures at all, just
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
license = "CC0-1.0"             # SPDX name of the art's licence
source = "https://..."          # optional: where the original art is from
width = 112                     # the pet's box, 24 to 160
height = 72
mirror = false                  # turn round when walking left (default true)
sit = "crouch"                  # or "legs-forward" (default)
crouch = 7                      # optional: pixels a crouching pet sinks

[colors]                        # optional named colours for `fill`
shell = "#16181f"
[colors.light]                  # optional: other values on light desktops
shell = "#eef1f6"

[face]
part = "shell"                  # the part that carries the face
x = 15                          # face area, inside that part
y = 23
width = 54                      # the face keeps its 208 x 150 shape best
height = 39                     #   when width : height is about 1.39
screen = false                  # true: glowing eyes on a dark screen (robot)
eyes = "#000000"                # optional fixed eye colour; else mood colours
eye_shape = "round"             # or "screen" (rounded rectangles, default)
glint = true                    # a white highlight in each eye
rest_eyes = "#8ad13f"           # optional calm eye colour; moods still
                                #   colour the eyes (ignored with `eyes`)
pupils = true                   # dark pupils ringed by the eye colour
mouth = "#ff9fc4"               # optional fixed mouth colour
mouth_shape = "cat"             # or "line" (default): the calm mouth

[[parts]]                       # listed back to front: later parts cover earlier ones
name = "leg-left"               # lowercase, unique
role = "leg"
side = "left"
image = "leg.svg"               # a picture, or instead:
# fill = "shell"                # a colour: a name above, "#rrggbb" or "eye"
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
# glow = true                   # glows in the eyes' colour
```

Order matters: draw what is behind first. Legs and claws usually come
before the body so it covers where they join. A `head` or `antenna` cannot
have a parent, and is always drawn over the other parts.

Dark parts vanish on dark desktops: give them `shadow = true` or
`edge = true` (on a picture the edge follows the drawing's outline), or a light version under `[colors.light]` and check both
looks.

## 6. Check it

```sh
alwaysbot character check path/to/pack
```

It runs the same checks as loading and prints every problem with what to
change. Fix them all; it also lists files the manifest does not use.

## 7. Look at it

```sh
alwaysbot character preview path/to/pack --out preview.html
```

Open the page in a browser. Pick each act (stand, walk, sit, sleep, fall,
climb, held, perform), moods and tricks (dance), in both looks, with "Show
the box" on to see the pet's box. With a headless browser, take still
pictures with a query, for example
`preview.html?act=walk&mood=happy&theme=light&at=250`, where `at` pauses
the animations that many milliseconds in. Walking is clearest at `at=10`
and `at=260`.

Look for: parts that come apart at the joints when they swing (move the
pivot to the joint, or let the body cover it), a face that sits off the
body or covers detail, limbs that cross the wrong way, things that vanish
on one of the two backgrounds, and a pet that floats above or sinks below
the bottom edge of its box.

Compare with the reference, change, check and look again until it reads as
the character at a glance at its small size.

## 8. Use or share it

- Use it: copy the folder into the folder `alwaysbot character folder`
  prints, then `alwaysbot character use <folder-name>` or pick it in the
  settings window.
- Share it: send it to the character store,
  <https://github.com/jaschadub/alwaysbot-characters>, as a pull request
  that adds `packs/<folder-name>/`; its `CONTRIBUTING.md` has the rules.
  Add a `README.md` with the credits and licence and a `preview.png`. Only
  original art under an open licence (CC0-1.0, CC-BY-4.0, CC-BY-SA-4.0,
  Apache-2.0 or MIT), and no lookalikes of characters, mascots or logos
  that belong to someone else.
