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
| `characters/` | The pet's character packs and [the guide to making one](../characters/SKILL.md) |

See [AGENTS.md](../AGENTS.md) for the layout in more depth, the conventions
and how to test by hand.

## Roadmap

- Packages in a package repository, so updates come by themselves.
- Pet mode: more tricks and moves, and checked on more desktops. The
  chosen character in the face's window too, not only when roaming.
- Voice polish: a download helper for models, in-process
  speech output.
- Coding agents run as Symbiont managed agents, inside the sandbox.
- Asking first from the terminal face and `alwaysbot chat`, not only the
  desktop face.
- macOS and Windows.
