# Character packs

How the pet looks when AlwaysBot roams the screen. Each folder here is a
pack that ships with AlwaysBot; people add their own under `characters/` in
AlwaysBot's folder (`alwaysbot character folder` prints where) and choose
one in the settings window or with `alwaysbot character use <name>`.

| Pack | What it is |
|---|---|
| `robot` | The original: a screen face on a small metal body. The default. Moves: `boot-up`, `wave`, `scan`, `beep`. |
| `ferris` | Ferris the crab, the Rust mascot. Walks sideways. Moves: `pinch`, `shuffle`, `wave`. |
| `cat` | A little black kitten with big green eyes. Twitches its ears and swishes its tail. Moves: `pounce`, `stretch`, `groom`, `tail-chase`. |

## What a pack is

A folder, named in lowercase letters, digits and dashes, holding:

- `character.toml`, the manifest: name, author, license, the pet's size,
  where the face goes, and a list of parts;
- optionally `moves.toml`, the character's own signature moves and traits
  (walking speed, how often it shows off);
- optionally `media.toml`, what it does during music and films;
- optionally `habits.toml`, eyes that stay open and what it puts on before
  a big stunt, such as a helmet;
- `states.toml`, how it looks while the bot listens, speaks and works
  (required for the character store and for built-in characters), and
  whether it floats instead of standing;
- the pictures the parts use: `.svg`, `.png` or `.webp`;
- optionally `README.md`, `LICENSE` and `preview.png`, which stay in the
  repository and are not built into the program.

Packs are data only. AlwaysBot never runs anything from a pack: the
manifest is read into fixed fields and checked, pictures are shown as
images, SVG files with scripts, event attributes or links outside the
picture are refused, and files are kept small (256 KB each, 1 MB for a
pack). The pet's animations belong to AlwaysBot and go by each part's role,
so a pack only draws. A pack may add signature moves of its own, such as a
kick, as a few poses of plain numbers (turn, shift and stretch its parts
within fixed limits) in `moves.toml`; AlwaysBot plays them. See "Give it
moves of its own" in SKILL.md. In the same way, `states.toml` can give
listening, speaking and working a look of their own (a looping pose, other
colors, eye color) and let a character without legs hover; see "Show what
the bot is doing" in SKILL.md.

[SKILL.md](SKILL.md) walks through making a pack step by step, including
every field. It is written so a coding agent can follow it too.

## Checking a pack

```sh
alwaysbot character check path/to/pack      # the same checks as loading
alwaysbot character preview path/to/pack     # a page that shows it moving
```

## Sharing one

Shared characters go to the character store,
[jaschadub/alwaysbot-characters](https://github.com/jaschadub/alwaysbot-characters),
not into this folder: people add them from the settings window ("Get more
characters…") or with `alwaysbot character add <name>`. Its
[CONTRIBUTING.md](https://github.com/jaschadub/alwaysbot-characters/blob/main/CONTRIBUTING.md)
says how to send one in: your own original art under an open license (CC0,
CC BY, CC BY-SA, Apache-2.0 or MIT), as a pull request that adds the pack's
folder under `packs/`.

This folder holds only the characters that ship with AlwaysBot. A new
built-in one also needs a `preview.png`, a row in the table above, and
`cargo test --locked -p alwaysbot-core character` to pass: every pack here
is built in and must pass its checks.
