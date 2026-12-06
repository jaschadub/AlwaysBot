# Install

AlwaysBot runs on Linux (64-bit x86) for now. Install a ready-built package,
or build it from source.

## Packages

Each [release](https://github.com/jaschadub/AlwaysBot/releases) has
ready-built packages for 64-bit x86 Linux, so you do not need Rust:

| File | For |
|---|---|
| `AlwaysBot_<version>_amd64.deb` | Debian, Ubuntu and their relatives. The desktop face and the `alwaysbot` command line program. |
| `AlwaysBot-<version>-1.x86_64.rpm` | Fedora, openSUSE and their relatives. The same two programs. |
| `AlwaysBot_<version>_amd64.AppImage` | Any distribution, without installing: the desktop face only. |
| `alwaysbot-<version>-linux-x86_64.tar.gz` | Both programs as plain files, for your own `PATH`. Needs the libraries listed under [Building the desktop face](#building-the-desktop-face) (the runtime ones, without `-dev`). |

On Ubuntu:

```sh
sudo apt install ./AlwaysBot_0.3.0-alpha_amd64.deb
alwaysbot init
alwaysbot-desktop
```

The package is called `always-bot` (`sudo apt remove always-bot` takes it
away again). It pulls in what the window and sound need, and recommends
`libgtk-layer-shell0` for [pet mode](pet-mode.md) on Wayland.
The desktop face is in your app launcher as AlwaysBot. Voice still needs
its models, see [Voice](voice.md).

The speech recognition built into the packages needs a processor with AVX2
(Intel since 2013, AMD since 2015). On an older one, build from source.

The packages are built by the release workflow in this repository and are
not on a package server yet, so updates come from the releases page.

## Checking a download

Every file comes with a `.sigstore.json` file: a [cosign](https://docs.sigstore.dev/cosign/system_config/installation/)
signature made by this repository's release workflow, with no long-lived
key, and recorded in the public Sigstore transparency log. To check a file
before installing it, with the version you downloaded:

```sh
cosign verify-blob AlwaysBot_0.3.0-alpha_amd64.deb \
  --bundle AlwaysBot_0.3.0-alpha_amd64.deb.sigstore.json \
  --certificate-identity "https://github.com/jaschadub/AlwaysBot/.github/workflows/release.yml@refs/tags/v0.3.0-alpha" \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

`Verified OK` means the file was built by that workflow from that tag and
has not changed since. `SHA256SUMS` is signed the same way; once it is
checked, `sha256sum -c --ignore-missing SHA256SUMS` checks the rest.

## From source

To build from source instead of [installing a package](#packages), you need
Rust 1.91 or newer for the command line program and the terminal face; the [desktop face](#building-the-desktop-face) needs Rust 1.92. Linux is the
supported platform for now. The build needs ALSA headers, CMake and Clang:

```sh
sudo apt install libasound2-dev cmake clang     # Debian/Ubuntu names
cargo install --locked --path crates/alwaysbot-cli

alwaysbot init                 # name your bot, pick a brain
alwaysbot doctor               # see what is missing
alwaysbot chat                 # talk to it in the terminal
alwaysbot face                 # or give it a face
```

`init` asks for the bot's name. Without an answer (or without a terminal) the
bot is called Buddy and wakes to "hey buddy"; `--name` picks another, and the
examples in these pages call theirs Pixel.

`doctor` ends with one of three verdicts: everything is in place, text chat
is ready but voice is not (the lines marked `missing` say what to get), or
there are problems that stop the bot from answering at all.

### Building the desktop face

```sh
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev
cargo run --release -p alwaysbot-desktop
```

The desktop face needs Rust 1.92 or newer and the WebKitGTK libraries above
(Debian/Ubuntu names). For [pet mode](pet-mode.md) on Wayland also install
`libgtk-layer-shell0`.

## Next

- [Pick a brain](brains.md): a local model, an API, Symbiont or a coding agent.
- [Set up voice](voice.md): wake word, speech recognition and the bot's voice.
- [Run fully local](local.md) if nothing should leave your machine.
