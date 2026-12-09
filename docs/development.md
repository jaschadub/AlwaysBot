# Development

```sh
cargo fmt --all
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

| Crate | Purpose |
|---|---|
| `alwaysbot-core` | Configuration, state machine, do-not-disturb, memory, reply parsing, personas, easter eggs |
| `alwaysbot-audio` | Speech detection, the voice loop core, wake word, speech recognition, speech output |
| `alwaysbot-brain` | The `Brain` trait, its backends and the shared turn logic |
| `alwaysbot` (`crates/alwaysbot-cli`) | The command line and the terminal face |
| `alwaysbot-desktop` | The face as a desktop window (Tauri), with its plain HTML/CSS/JS in `ui/` |
| `alwaysbot-layer` | Puts the pet on a Wayland overlay layer through gtk-layer-shell |
| `symbiont/` | The agent, tools and policy presets installed into the Symbiont project |
| `characters/` | The pet's character packs and [the guide to making one](https://github.com/jaschadub/AlwaysBot/blob/main/characters/SKILL.md) |

See [AGENTS.md](https://github.com/jaschadub/AlwaysBot/blob/main/AGENTS.md) for the layout in more depth, the conventions
and how to test by hand.

What comes next is in the [roadmap](roadmap.md). How to send a change is
in [Contributing](contributing.md).

## The documentation site

These pages are also published at
[docs.alwaysbot.org](https://docs.alwaysbot.org/), built with
[Zensical](https://zensical.org/) from `zensical.toml` by the
`Documentation` workflow on every push to `main` that touches `docs/`. To
preview a change:

```sh
pip install zensical
zensical serve        # http://localhost:8000
```

Keep links between pages relative (`voice.md`, `images/hero.png`) so they
work both on GitHub and on the site; link files outside `docs/` by their
full GitHub address. A new page also needs a line in the `nav` list in
`zensical.toml` and in the table in `docs/README.md`.
