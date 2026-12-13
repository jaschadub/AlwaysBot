# Contributing

Thanks for helping with AlwaysBot. Bug reports, ideas, documentation, code
and new characters are all welcome.

## Reporting a bug

Open an [issue](https://github.com/jaschadub/AlwaysBot/issues) and say:

- your distribution, desktop and session (for example Ubuntu 24.04,
  Hyprland on Wayland) and the AlwaysBot version and build (`alwaysbot --version`, which shows the commit and build date);
- which brain and voice you use;
- what you did, what you expected and what happened;
- the output of `alwaysbot doctor`, after removing anything private such as
  tokens, addresses or folder names.

A security problem does not go in an issue. Report it privately through the
[Security tab](https://github.com/jaschadub/AlwaysBot/security) instead
([Security](security.md)).

## Ideas

Open an issue first for a new feature or a large change, so we can agree on
the shape before you spend time on it. Small fixes can go straight to a pull
request. The [roadmap](roadmap.md) shows what is planned.

## Building and checking

See [Install](install.md#from-source) for the system packages and Rust
version, [Development](development.md) for the crates, and
[AGENTS.md](https://github.com/jaschadub/AlwaysBot/blob/main/AGENTS.md) for
the layout, conventions and testing by hand. Before every commit run:

```sh
cargo fmt --all
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

CI runs the same three. Build with `--locked` so the versions in
`Cargo.lock` are the ones tested. The wake word engine,
[rustpotter-ng](https://github.com/jaschadub/rustpotter-ng), comes from its
own repository, pinned to a commit in `crates/alwaysbot-audio/Cargo.toml`.

Once a week, and on demand from the Actions tab, a separate workflow runs
`cargo audit` against `Cargo.lock`. Run it locally with
`cargo install cargo-audit --locked && cargo audit` before changing
dependencies.

## Pull requests

1. Fork the repository and make a branch for your change.
2. Keep to one change per pull request. Add or update tests for anything
   that changes behavior.
3. Update the documentation with it. The README stays a short pitch;
   details go in the page under `docs/` for that subject, and a new page
   also needs a line in `zensical.toml` and in `docs/README.md`.
4. Write commit messages that say what the change does, in plain words.
5. Open the pull request against `main` and say what it changes and how you
   tested it, especially on which desktop and with which audio setup.

Pull requests are reviewed by the maintainer. A change may be asked to
shrink, split or wait for a later release.

## Characters

New looks for the pet are very welcome. A character pack is data only: a
manifest and pictures, no code
([how packs are checked](security.md#character-packs)). The step-by-step
guide is
[characters/SKILL.md](https://github.com/jaschadub/AlwaysBot/blob/main/characters/SKILL.md).

- **Original characters only.** Draw your own character. No lookalikes of
  existing characters, mascots, logos or brands, including a redrawing "in
  the style of" one.
- **Your art, a license that allows sharing.** Say who drew it and under
  which license (CC0, CC BY, Apache-2.0, MIT and the like).
- **Check it first** with `alwaysbot character check <folder>` and look at
  it with `alwaysbot character preview <folder>` in both looks.

Character packs are moving to their own repository,
`jaschadub/alwaysbot-characters`, where people will be able to browse and
pick characters to add. Until it opens, send packs to this repository as
[characters/README.md](https://github.com/jaschadub/AlwaysBot/blob/main/characters/README.md)
describes.

## License

AlwaysBot is open source under the
[Apache 2.0 license](https://github.com/jaschadub/AlwaysBot/blob/main/LICENSE).
Anything you contribute is under the same license, as section 5 of the
license says. There is no separate agreement to sign.
