# Contributing to AlwaysBot

Thanks for helping. Bug reports, ideas, documentation, code and new
characters are all welcome. The full guide is the
[Contributing](docs/contributing.md) page; in short:

- **Bugs:** open an issue with your distribution, desktop and session, the
  AlwaysBot version, your brain and voice, what happened, and the output of
  `alwaysbot doctor` with anything private removed.
- **Security problems:** never in an issue. Use **Report a vulnerability**
  in the [Security tab](https://github.com/jaschadub/AlwaysBot/security);
  see [SECURITY.md](SECURITY.md).
- **Features and large changes:** open an issue first so we can agree on the
  shape. Small fixes can go straight to a pull request.
- **Before every commit:**
  ```sh
  cargo fmt --all
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo test --locked --workspace
  ```
  The layout and conventions are in [AGENTS.md](AGENTS.md) and
  [Development](docs/development.md).
- **Pull requests:** one change each, against `main`, with tests for
  changed behaviour and the matching `docs/` page updated. Say how you tested
  it.
- **Characters:** original characters only, no lookalikes of existing
  characters, mascots or brands; your own art under a licence that allows
  sharing; checked with `alwaysbot character check`. See
  [characters/SKILL.md](characters/SKILL.md).
- **Licence:** contributions are under Apache-2.0, like the rest of the
  project.
