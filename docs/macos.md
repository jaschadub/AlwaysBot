# macOS

> **Status: in progress, not yet tried on a real Mac.** Mac support is
> being built on the `feat/macos` branch. It builds and its tests run on
> GitHub's Apple silicon Macs; nobody has used it on a desktop yet.

## What to expect

| Part | On a Mac |
|---|---|
| Text chat, memory, notes, personality, do-not-disturb | Same as on Linux |
| Brains: Ollama, APIs, Claude Code, Codex, Cursor | Same as on Linux. Programs installed with Homebrew, npm and the like are found even when the app is opened from Finder |
| The face window | Floats on top, see-through around the head; clicks outside the head and the chat go to the window underneath |
| Light and dark | Follows System Settings > Appearance |
| Menu bar icon | The tray menu sits in the menu bar; the app has no Dock icon |
| Hotkey (`voice.hotkey`, default `ctrl+alt+space`, which is Control-Option-Space) | Works without any extra permission |
| Microphone, wake word, Whisper, echo cancelling | Built in; macOS asks for the microphone the first time |
| Muting during calls (`voice.mute_during_calls`) | Notices a call when another program records from the microphone (macOS 14 or newer) or any camera is on. macOS does not say which program has the camera, so the note says "a camera" |
| Noticing music and video (dancing to music, keeping quiet over a film) | Known players are noticed when they play sound, on macOS 14 or newer: Spotify, Music, Podcasts, TIDAL, TV, QuickTime, VLC, IINA, mpv and others. A browser cannot say which page plays on a Mac, so any browser playing sound counts as video; a song on YouTube Music in a browser makes the bot keep quiet rather than dance |
| Sweating under load | Same as on Linux, from the processor's counters, memory pressure and swap |
| Finishing a thought, noise mid-sentence, the mic test | Same as on Linux |
| Pet stunts and their switches, signature moves, pet size, parachute and throw | Same as on Linux. Carrying and throwing follow the real pointer, which macOS tells without asking for any permission |
| Settings tabs, chat colors, light/dark choice | Same as on Linux |
| Sound devices | Every input and output Core Audio sees can be picked in Settings |
| Pet mode | Roams the screen and stands on other windows, which macOS lists without asking for any permission. Its floor is above the Dock, and it is drawn above the Dock, so with an auto-hiding Dock it stays in sight on the screen's bottom edge when the Dock slides up. With the Dock on the left or right it can walk over the Dock's edge; the Dock stays clickable everywhere except right under the pet |
| Symbiont tools, `alwaysbot symbiont up` | Not decided yet: Symbiont confines tools with Linux kernel features (Landlock), and setup asks for that sandbox. Use the `direct` brain (Ollama) for now |
| Signed, notarized download | Not yet. The test build is unsigned (see below) |

## Trying the test build

Each push to `feat/macos` builds an unsigned disk image for Apple silicon
Macs (M1 and later) with macOS 12 or newer.

1. Open the [macOS workflow runs](https://github.com/jaschadub/AlwaysBot/actions/workflows/macos.yml?query=branch%3Afeat%2Fmacos),
   pick the newest green run, and download `alwaysbot-macos-arm64` at the
   bottom of its page. Unzip it to get the `.dmg`.
2. Open the `.dmg` and drag AlwaysBot to Applications.
3. The app is not signed, so macOS refuses to open it at first. Either
   right-click (Control-click) it in Applications and choose **Open**, then
   **Open** again; or in a terminal:
   ```sh
   xattr -dr com.apple.quarantine /Applications/AlwaysBot.app
   ```
4. Start it. The welcome window looks for Ollama (`brew install ollama`,
   then `ollama serve` or the Ollama app) and offers a model.

The command line program is inside the app:
`/Applications/AlwaysBot.app/Contents/MacOS/alwaysbot`. Link it onto your
`PATH` to use `alwaysbot doctor`, `alwaysbot chat` and the rest:

```sh
ln -s /Applications/AlwaysBot.app/Contents/MacOS/alwaysbot /usr/local/bin/alwaysbot
```

## Building from source

```sh
xcode-select --install          # compilers and the macOS SDK
brew install cmake              # for Whisper
curl https://sh.rustup.rs -sSf | sh
cargo build --release --locked
./target/release/alwaysbot-desktop
```

Started from a terminal, macOS asks whether the terminal app may use the
microphone, not AlwaysBot.

## Where files are

Settings, memory and models live in
`~/Library/Application Support/alwaysbot` (set `ALWAYSBOT_HOME` to use
another folder). Elsewhere in these docs that folder is called
`~/.config/alwaysbot`.

## Permissions macOS asks for

- **Microphone**, the first time the bot listens. If you said no, turn it
  on again in System Settings > Privacy & Security > Microphone.
- Nothing else. The pet finds other windows from the system's window
  list, which tells where windows are and which app owns them; their
  titles and contents are not read, so no screen recording permission is
  needed.

## What to report

When something is off, `alwaysbot doctor` and the output of the app started
from a terminal (`/Applications/AlwaysBot.app/Contents/MacOS/alwaysbot-desktop`)
help most. Say which Mac (Apple silicon or Intel) and which macOS version.
