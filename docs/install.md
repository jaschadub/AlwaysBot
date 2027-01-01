# Install

AlwaysBot runs on Linux (64-bit x86), with newer and less tried builds
for [Windows 11](#windows) and Apple silicon Macs. On Linux or a Mac, run the
[install script](#install-script), install a ready-built package yourself,
or build it from source.

## Install script

`install.sh` does the steps on this page for you. It finds the newest
release (betas included), picks the right file (the .deb on Debian and
Ubuntu, the .rpm on Fedora and openSUSE, the Arch Linux package on Arch
and its relatives, the AppImage on other distributions and on read-only
systems such as Fedora Silverblue, Bazzite and SteamOS, the
.dmg on an Apple silicon Mac), checks it
against the release's `SHA256SUMS` and, when
[cosign](https://docs.sigstore.dev/cosign/system_config/installation/) is
installed, the signature on `SHA256SUMS` (see
[Checking a download](#checking-a-download)). A mismatch stops it before
anything is installed.

By default it installs only AlwaysBot, with its icon in your app menu
(in Applications on a Mac), whichever file it picked. For a package it asks whether new
versions should [come with your system's updates](#updates-with-your-system)
(the default is no). Then it lists the optional parts
it found and the ones missing (gtk-layer-shell for
[pet mode](pet-mode.md) on Wayland, the speech recognition model, Piper
and its voice, Ollama with a model) and asks one question, "Set up the
optional parts now?", which defaults to no. A yes walks through the
missing parts and asks before each one. A no is fine: the
[welcome window](#first-start) finds or offers a model on first start,
and Settings under Voice downloads the voice parts. It ends with
`alwaysbot doctor`.

It says what each `sudo` is for before asking for your password, and it
explains every step in comments. Read it before you run it:

```sh
curl -fsSLO https://alwaysbot.org/install.sh
less install.sh
bash install.sh
```

When you already trust it, the same in one line:

```sh
curl -fsSL https://alwaysbot.org/install.sh | bash
```

Options go after `bash install.sh`, or after `bash -s --` in the
one-line form (`curl -fsSL https://alwaysbot.org/install.sh | bash -s -- --dry-run`):

| Option | What it does |
|---|---|
| `--dry-run` | Shows every step and command, changes nothing. |
| `--yes` | Does not ask about installing AlwaysBot itself. Installs no optional parts on its own. |
| `--with-updates` | Adds [AlwaysBot's package source](#updates-with-your-system) without asking. |
| `--no-updates` | Does not ask about the package source. |
| `--with-extras` | Installs every missing optional part without asking. |
| `--with-ollama` | Installs Ollama and a model picked by your computer's memory, without asking. |
| `--with-voice` | Installs the speech recognition model and Piper with its voice, without asking. |
| `--with-layer-shell` | Installs gtk-layer-shell without asking. |
| `--no-ollama`, `--no-voice`, `--no-layer-shell` | Leaves that part out of the walk-through. |
| `--release TAG` | Installs that release (such as `v0.4.0-rc.4`) instead of the newest. |
| `--format FORMAT` | `deb`, `rpm`, `arch`, `appimage` or `tarball` instead of the automatic pick (Linux). |
| `--require-signature` | Stops when cosign is not installed, instead of going on the checksum alone. |

With no terminal to ask on (the one-line form inside another script),
every question counts as a no, and no optional part is installed unless a
`--with-...` option names it. Ollama's own
installer comes from ollama.com and uses `sudo` itself; the script says
so before running it. Installing Piper runs `pipx ensurepath`, which puts
`~/.local/bin` on your `PATH`.

To find the newest release it asks api.github.com, which allows 60
anonymous requests an hour per network address. When that is used up it
falls back to github.com's latest-release link, which skips releases
marked as pre-releases. Set `GITHUB_TOKEN` (or `GH_TOKEN`) to lift the
limit; the script sends it to api.github.com only.

The script is written for bash, including the bash 3.2 that comes with
macOS, and needs `curl` and `sha256sum` (or `shasum`). The same file is
in the repository as
[`install.sh`](https://github.com/jaschadub/AlwaysBot/blob/main/install.sh).

## Packages

Each [release](https://github.com/jaschadub/AlwaysBot/releases) has
ready-built packages for 64-bit x86 Linux, so you do not need Rust:

| File | For |
|---|---|
| `AlwaysBot_<version>_amd64.deb` | Debian, Ubuntu and their relatives. The desktop face and the `alwaysbot` command line program. |
| `AlwaysBot-<version>-1.x86_64.rpm` | Fedora, openSUSE and their relatives. The same two programs. |
| `alwaysbot-<version>-1-x86_64.pkg.tar.zst` | Arch Linux and its relatives (EndeavourOS, Manjaro). The same two programs, built on Arch. The version has no hyphen here (`0.4.0rc.4`). See [Arch Linux](#arch-linux). |
| `AlwaysBot_<version>_amd64.AppImage` | Any distribution, without installing: the desktop face only, without the `alwaysbot` command line program (take the `.tar.gz` for that). Make it executable first (`chmod +x`). On its own it is not in the app menu; `bash install.sh --format appimage` installs it with its icon there (to remove it, delete `~/.local/bin/AlwaysBot.AppImage` and `~/.local/share/applications/alwaysbot.desktop`). If it does not start on Ubuntu 22.04 or newer, install FUSE 2: `sudo apt install libfuse2t64` (`libfuse2` on 22.04). |
| `alwaysbot-<version>-linux-x86_64.tar.gz` | Both programs as plain files, for your own `PATH`. Needs the libraries listed under [Building the desktop face](#building-the-desktop-face) (the runtime ones, without `-dev`). Run `alwaysbot launcher on` once to put AlwaysBot in the app menu. |

On Ubuntu:

```sh
sudo apt install ./AlwaysBot_0.4.0-rc.4_amd64.deb
```

Then open AlwaysBot from your app launcher; see [First start](#first-start).
Without a launcher (a bare Hyprland or Sway setup), run `alwaysbot-desktop`,
and `alwaysbot autostart on` to start it with your session. [Wayland](wayland.md) has the window rules that keep the face on
top, and `alwaysbot-desktop --quit` closes it when there is no tray.

The package is called `always-bot` (`sudo apt remove always-bot` takes it
away again). It pulls in what the window and sound need, and recommends
`libgtk-layer-shell0` for [pet mode](pet-mode.md) on Wayland.
The desktop face is in your app launcher as AlwaysBot. Voice still needs
its models, see [Voice](voice.md).

### Arch Linux

Releases after 0.4.0-beta.3 carry an Arch Linux package, built on Arch
against its own libraries. Install it with pacman, which pulls in the
libraries it needs:

```sh
sudo pacman -U ./alwaysbot-<version>-1-x86_64.pkg.tar.zst
```

The package is called `alwaysbot` (`sudo pacman -R alwaysbot` takes it
away again). For [pet mode](pet-mode.md) on Wayland also install
`gtk-layer-shell`; `pacman -Qi alwaysbot` lists the other optional
helpers (Ollama, PipeWire, clipboard and screenshot tools, cosign). Update
the system (`sudo pacman -Syu`) before installing if pacman cannot find a
library. Arch's own `cosign` package checks the signature, as in
[Checking a download](#checking-a-download).

It is not in the AUR yet. To build the package yourself from a checkout
of the repository (the same script the release uses):

```sh
sudo pacman -S --needed base-devel git rust clang cmake alsa-lib gtk3 webkit2gtk-4.1 libayatana-appindicator librsvg xdotool
packaging/arch/build-package.sh            # the package lands in target/arch/
sudo pacman -U target/arch/alwaysbot-*.pkg.tar.zst
```

It builds from the last commit (uncommitted changes are left out) and runs
the tests first; `packaging/arch/build-package.sh target/arch --nocheck`
skips them.

The speech recognition built into the packages needs a processor with AVX2
(Intel since 2013, AMD since 2015). On an older one, build from source.

The packages are built by the release workflow in this repository. To get
new versions with your system's updates, add
[AlwaysBot's package source](#updates-with-your-system).

### Windows

Releases from 0.4.0-rc.3 on carry `AlwaysBot_<version>_x64-setup.exe` for
64-bit Intel and AMD PCs with Windows 11. It installs for your user only,
without administrator rights. It is signed with cosign like every other
file, but not with a Windows certificate yet, so SmartScreen says "Windows
protected your PC": press **More info**, then **Run anyway**. The
[Windows notes](windows.md) say what works there and what does not yet.

<!-- Keeps older links to this section working. -->
<a id="experimental-mac-test-build"></a>

### Mac

Releases also carry `AlwaysBot_<version>_aarch64_unsigned.dmg`
for Apple silicon Macs (M1 and later) with macOS 12 or newer. Mac support
is not finished: expect rough edges, and see the status of each part in the
[Mac notes](macos.md). The Symbiont brain is not set up for the Mac yet; use
a model on this computer (Ollama), an API key or a coding agent.

The app is signed with cosign like every other file, but not by Apple, so
macOS refuses to open it at first:

1. Open the `.dmg` and drag AlwaysBot to Applications.
2. Right-click (Control-click) AlwaysBot in Applications, choose **Open**,
   then **Open** again. On macOS 15 (Sequoia) and newer that menu no longer
   lets it through: open it once, then go to System Settings > Privacy &
   Security and press **Open Anyway** next to AlwaysBot. If macOS says the
   app "is damaged and can't be opened", that is the same refusal; the
   terminal command below clears it. Or, in a terminal:
   ```sh
   xattr -dr com.apple.quarantine /Applications/AlwaysBot.app
   ```

3. The first time the bot listens, macOS asks whether AlwaysBot may use
   the microphone. If you said no, allow it later in System Settings >
   Privacy & Security > Microphone.

4. After an update, the microphone may hear nothing: the app is not
   signed with an Apple Developer ID, so macOS does not recognize the new
   build as the app you allowed. Reset the permission, then restart
   AlwaysBot and allow the microphone again when macOS asks:
   ```sh
   tccutil reset Microphone dev.alwaysbot.desktop
   ```

The command line program is inside the app. To run it as `alwaysbot`:

```sh
sudo mkdir -p /usr/local/bin
sudo ln -sf /Applications/AlwaysBot.app/Contents/MacOS/alwaysbot /usr/local/bin/alwaysbot
```

On a Mac, AlwaysBot's folder is `~/Library/Application Support/alwaysbot`;
use it wherever these pages say `~/.config/alwaysbot`.

## First start

The first time AlwaysBot opens (there is no configuration file yet), a
welcome window comes up next to the pet:

<p align="center">
  <img src="images/first-start.png" width="400" alt="The welcome window: the bot's name and personality, the model found in Ollama, and the model's first hello">
</p>

1. **Your bot.** Its name, which is also its wake word, and a personality. **On your
   desktop** picks the pet that roams or a simple window that stays put, and
   shows it right away. Where the desktop cannot show the pet, the window
   appears and the reason is there.
2. **Who answers.** AlwaysBot looks for model servers on this computer only
   (127.0.0.1): Ollama, LM Studio, llama.cpp's server or LocalAI, vLLM,
   Jan and Unsloth, on their usual ports. It lists the chat models they have
   and picks one, preferring Gemma 4. [Unsloth](brains.md#unsloth) asks for
   an access token first. Coding agents whose program is installed are
   offered too, marked as not local, and never picked for you.
   - Ollama runs but has no model: it offers one download, picked by your
     computer's memory (`gemma4:e2b` under 12 GB, otherwise `gemma4:e4b`),
     and shows its progress. The other sizes are in the same list.
   - Ollama is installed but stopped: **Start Ollama** starts it.
   - Nothing at all: it links Ollama's download page and shows its install
     command. The window notices by itself once Ollama runs.

   At any point you can pick **An API key** instead (OpenAI, Anthropic or
   OpenRouter: paste the key, press **Check key**, pick a model) or **A
   coding agent** that is installed. Both send what you say to that service,
   which bills your own key or plan; the window says so next to them.
   **Your own server** takes the address of a bigger computer of yours that
   runs models, and **Symbiont** has a button that sets it up once `symbi`
   is installed.
3. **Say hello** asks the model for one sentence, so you know it answers
   before you start. The first answer can take a minute while the model
   loads.
4. **Start chatting** saves your choices and opens the chat. **Not now**
   closes the window; it comes back on the next start until you finish it.

You can open it again from the tray menu (**Change who answers…**) or from
**Pick a model or service…** under Brain in the settings; it then
keeps the name and personality unless you change them.

`alwaysbot init` does the same in a terminal: without `--brain` it looks for
local models, asks which one when there are several, or says what to install
and which model to download. The desktop app then starts as the pet too.

A new install answers with a local model through the `direct` brain.
Tools such as the weather and web APIs run inside Symbiont under your
[permissions](permissions.md); switch to it when you want the bot to do
things. That takes Linux and Symbiont's `symbi` program, 3.0.1 or newer, installed first
([Brains](brains.md#symbiont)). A configuration file from an earlier
version that does not name a brain keeps Symbiont.

## Checking a download

Every file comes with a `.sigstore.json` file: a [cosign](https://docs.sigstore.dev/cosign/system_config/installation/)
signature made by this repository's release workflow, with no long-lived
key, and recorded in the public Sigstore transparency log. To check a file
before installing it, with the version you downloaded:

```sh
cosign verify-blob AlwaysBot_0.4.0-rc.4_amd64.deb \
  --bundle AlwaysBot_0.4.0-rc.4_amd64.deb.sigstore.json \
  --certificate-identity "https://github.com/jaschadub/AlwaysBot/.github/workflows/release.yml@refs/tags/v0.4.0-rc.4" \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

`Verified OK` means the file was built by that workflow from that tag and
has not changed since. `SHA256SUMS` is signed the same way; once it is
checked, `sha256sum -c --ignore-missing SHA256SUMS` checks the rest (on a
Mac: `shasum -a 256 -c --ignore-missing SHA256SUMS`). On a Mac, install
cosign with `brew install cosign`.

## Updates

AlwaysBot looks for a newer release once a day. **This contacts
api.github.com**: one plain request for the list of releases, with
`AlwaysBot/<version>` as its only identifying header; no account, token or
anything about you. It keeps only the time of the last look and the newest
version it saw, in `update.json` in its folder. To turn it off, untick "Look
for a newer version once a day" on the settings window's Privacy tab, or
put this in `config.toml`:

```toml
[updates]
check = false
```

`channel = "stable"` under `[updates]` skips betas; on a beta build the
default, `beta`, includes them (betas count as betas from their version,
even when the release is not marked as a pre-release).

When a new version is out, the bot brings you an envelope, quietly: no sound
and no window. Open it for the version and a link to its release notes
(shown, never read aloud). The settings window's Privacy tab says the same,
with **Look now** and **Download and verify**:

1. It works out how AlwaysBot was installed: from an AppImage, the .deb
   package (`dpkg -S`), the .rpm package (`rpm -qf`) or the Arch Linux
   package (`pacman -Qo`), or on Windows with the installer. Built from
   source or from the tarball, and on a Mac, it only shows the release page.
   With [AlwaysBot's package source](#updates-with-your-system) set up it
   downloads nothing, and shows your system's own update command.
2. It downloads the matching file into `~/Downloads`, with its
   `.sigstore.json` signature.
3. It checks the file's SHA-256 against the release's `SHA256SUMS`, then
   its signature with
   `cosign verify-blob --bundle <file>.sigstore.json --certificate-identity https://github.com/jaschadub/AlwaysBot/.github/workflows/release.yml@refs/tags/v<version> --certificate-oidc-issuer https://token.actions.githubusercontent.com <file>`
   when [cosign](https://docs.sigstore.dev/cosign/system_config/installation/)
   is installed. Without cosign it says that the checksum matched but the
   signature could not be checked. On Ubuntu, cosign's own `.deb` from
   [its releases](https://github.com/sigstore/cosign/releases) installs with
   `sudo apt install ./cosign_<version>_amd64.deb`.
4. A file that fails either check is deleted, and nothing is kept.
5. It never installs anything. It shows the command, for example:

   ```sh
   sudo apt install /home/you/Downloads/AlwaysBot_0.4.1_amd64.deb
   ```

   (`sudo dnf install …` for the .rpm, `sudo pacman -U …` for the Arch
   package; for an AppImage, `chmod +x` and a
   move over the old file; on Windows, a PowerShell command that starts
   the installer.)

From a terminal:

```sh
alwaysbot update check       # look now, whatever the daily setting
alwaysbot update download    # download, check and show the install command
```

### Updates with your system

AlwaysBot has a package source for apt, dnf, zypper and pacman. With it, new
versions arrive when you update the rest of your system. The install script
offers to add it (`--with-updates` does so without asking), or add it
yourself.

Debian, Ubuntu and their relatives:

```sh
sudo install -d -m 755 /etc/apt/keyrings
sudo curl -fsSL -o /etc/apt/keyrings/alwaysbot.asc https://docs.alwaysbot.org/packages/alwaysbot.asc
sudo curl -fsSL -o /etc/apt/sources.list.d/alwaysbot.sources https://docs.alwaysbot.org/packages/apt/alwaysbot.sources
sudo apt update && sudo apt install always-bot
```

Fedora:

```sh
sudo curl -fsSL -o /etc/yum.repos.d/alwaysbot.repo https://docs.alwaysbot.org/packages/rpm/alwaysbot.repo
sudo dnf install always-bot
```

openSUSE:

```sh
sudo curl -fsSL -o /etc/zypp/repos.d/alwaysbot.repo https://docs.alwaysbot.org/packages/rpm/alwaysbot.repo
sudo zypper install always-bot
```

Arch Linux and its relatives:

```sh
curl -fsSLO https://docs.alwaysbot.org/packages/alwaysbot.asc
sudo pacman-key --add alwaysbot.asc
sudo pacman-key --lsign-key "$(gpg --show-keys --with-colons alwaysbot.asc | awk -F: '$1 == "fpr" { print $10; exit }')"
printf '\n[alwaysbot]\nServer = https://docs.alwaysbot.org/packages/arch/stable\n' | sudo tee -a /etc/pacman.conf
sudo pacman -Syu alwaysbot
```

This source is the `stable` channel: final releases, or the newest release
of any kind until the first final one is out. For betas too, change `stable`
to `beta` in the file you added (`/etc/pacman.conf` on Arch).

Every package and list there is signed with AlwaysBot's package key, and a
package gets in only after its release signature was checked. The `.rpm`
there carries that key's signature inside, so its checksum differs from the
one on the releases page.

Your system decides when it updates. Ubuntu's automatic updates cover only
Ubuntu's own packages at first; to include AlwaysBot, put this in
`/etc/apt/apt.conf.d/52alwaysbot`:

```
Unattended-Upgrade::Origins-Pattern:: "origin=AlwaysBot";
```

To stop, delete the file you added (on Arch, the `[alwaysbot]` lines).
AlwaysBot stays installed.

## From source

To build from source instead of [installing a package](#packages), you need
Rust 1.95 or newer (the workspace's `rust-version`), for the command line program, the terminal face and the [desktop face](#building-the-desktop-face). Linux is the
supported platform for now. The build needs ALSA headers, CMake and Clang:

```sh
sudo apt install libasound2-dev cmake clang     # Debian/Ubuntu names
# Arch: sudo pacman -S --needed base-devel rust alsa-lib cmake clang
cargo install --locked --path crates/alwaysbot-cli

alwaysbot init                 # name your bot, find a local model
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

The desktop face needs Rust 1.95 or newer and the WebKitGTK libraries above
(Debian/Ubuntu names; on Arch: `webkit2gtk-4.1 gtk3 libayatana-appindicator
librsvg xdotool`). For [pet mode](pet-mode.md) on Wayland also install
`libgtk-layer-shell0` (`gtk-layer-shell` on Arch).

The packages and the [install script](#install-script) put AlwaysBot in
the app menu. For a build of your own,
copy both programs somewhere on your `PATH` and add the entry:

```sh
install -m 755 target/release/alwaysbot target/release/alwaysbot-desktop ~/.local/bin/
alwaysbot launcher on        # or off, or status
```

It writes `~/.local/share/applications/alwaysbot.desktop` and the icon, and
never touches an entry it did not write.

## Next

- [Pick a brain](brains.md): a local model, an API, Symbiont or a coding agent.
- [Set up voice](voice.md): wake word, speech recognition and the bot's voice.
- [Run fully local](local.md) if nothing should leave your machine.
