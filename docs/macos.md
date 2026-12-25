# macOS

> **Status: experimental.** Mac support is part of main and every release
> carries a Mac app. It builds and its tests run on GitHub's Apple silicon
> Macs, and first tries on a real Mac have started; expect rough edges.

## What to expect

| Part | On a Mac |
|---|---|
| Text chat, memory, notes, personality, do-not-disturb | Same as on Linux |
| Brains: Ollama, APIs, Claude Code, Codex, Cursor, opencode | Same as on Linux. Programs installed with Homebrew, npm and the like are found even when the app is opened from Finder |
| The face window | Floats on top, see-through around the head; clicks outside the head and the chat go to the window underneath |
| Light and dark | Follows System Settings > Appearance |
| Menu bar icon | The tray menu sits in the menu bar; the app has no Dock icon |
| Hotkey (`voice.hotkey`, default `ctrl+alt+space`, which is Control-Option-Space) | Works without any extra permission |
| Microphone, wake word, Whisper, echo canceling | Built in; macOS asks for the microphone the first time |
| Muting during calls (`voice.mute_during_calls`) | Notices a call when another program records from the microphone (macOS 14 or newer) or any camera is on. macOS does not say which program has the camera, so the note says "a camera" |
| Noticing music and video (dancing to music, keeping quiet over a film) | Known players are noticed when they play sound, on macOS 14 or newer: Spotify, Music, Podcasts, TIDAL, TV, QuickTime, VLC, IINA, mpv and others. A browser cannot say which page plays on a Mac, so any browser playing sound counts as video; a song on YouTube Music in a browser makes the bot keep quiet rather than dance |
| Sweating under load | Same as on Linux, from the processor's counters, memory pressure and swap |
| Finishing a thought, noise mid-sentence, the mic test | Same as on Linux |
| Pet stunts and their switches, signature moves, pet size, parachute and throw | Same as on Linux. Carrying and throwing follow the real pointer, which macOS tells without asking for any permission |
| Settings tabs, chat colors, light/dark choice | Same as on Linux |
| Sound devices | Every input and output Core Audio sees can be picked in Settings |
| Pet mode | Roams the screen and stands on other windows, which macOS lists without asking for any permission. Its floor is above the Dock, and it is drawn above the Dock, so with an auto-hiding Dock it stays in sight on the screen's bottom edge when the Dock slides up. With the Dock on the left or right it can walk over the Dock's edge; the Dock stays clickable everywhere except right under the pet |
| Resizing the face window | Same as on Linux; clicks outside the face still go to the window underneath |
| Big stunts only on an idle desktop | Same as on Linux: the window server tells how long since the last key press or pointer move, without any permission and without saying which key |
| Clipboard help | Reads the clipboard's text with macOS's own `pbpaste` |
| Screenshot questions | You drag over a part of the screen with macOS's own screenshot tool. The first time, macOS asks to allow AlwaysBot under Privacy & Security > Screen Recording. Reading words in the picture needs `brew install tesseract` |
| Start at login (`alwaysbot autostart on`) | A LaunchAgent in `~/Library/LaunchAgents` |
| Voice setup in Settings (download hearing and voice, teach the wake word, mic test) | Same as on Linux. Without a speech server or Piper the bot speaks with the macOS system voice, so it talks out of the box. For a more natural voice install Piper with `brew install pipx && pipx install piper-tts`, or without Homebrew `python3 -m pip install --user pipx && python3 -m pipx install piper-tts`; Settings shows the line that fits this Mac while Piper is missing and offers the Piper voice download once it is installed |
| Morning brief | Same as on Linux |
| Activity log, memory view, backup and restore, voice preview, update notice, `doctor --fix` | Same as on Linux |
| Not on a Mac yet | Now-playing controls under the chat, noticing other apps' notifications, reading selected text, and moving the pet to another display; each says so when asked |
| Symbiont tools, `alwaysbot symbiont up` | Not available yet: Symbiont confines tools with Linux kernel features (Landlock), so Settings and the welcome window do not offer the Symbiont brain on a Mac, and `alwaysbot brain set symbiont` and `alwaysbot symbiont init` say so instead of setting it up. Use a local model (Ollama), an API key or a coding agent. Web search, `alwaysbot tools` and approvals are Symbiont parts too. The morning brief's calendar and mail do not need Symbiont: `alwaysbot mcp add` and `alwaysbot mcp enable` work on a Mac |
| Microphone access | macOS asks the first time AlwaysBot opens the microphone. If the mic test hears only silence, it says what macOS decided: if access is off, turn it on in System Settings > Privacy & Security > Microphone, then quit and restart AlwaysBot. Builds from before December 12, 2026 could not ask, so macOS denied the microphone without listing AlwaysBot there. After an update macOS may not recognize the new build and keep the microphone silent (see [After an update](#after-an-update-the-microphone-hears-nothing)) |
| Signed, notarized download | Not yet. The test build is unsigned (see below) |

## Trying the test build

The build is for Apple silicon Macs (M1 and later) with macOS 12 or newer.

1. Download `AlwaysBot_<version>_aarch64_EXPERIMENTAL-unsigned.dmg` from the
   newest [release](https://github.com/jaschadub/AlwaysBot/releases). For
   something newer than the last release, open the [macOS workflow runs](https://github.com/jaschadub/AlwaysBot/actions/workflows/macos.yml?query=branch%3Amain),
   pick the newest green run and download `alwaysbot-macos-arm64` at the
   bottom of its page (you need to be signed in to GitHub); unzip it to get
   the `.dmg`.
2. Open the `.dmg` and drag AlwaysBot to Applications.
3. The app is not signed with an Apple Developer ID, so macOS refuses to
   open it at first. Either try to open it once, then go to System Settings
   > Privacy & Security and press **Open Anyway** (on older macOS:
   right-click it in Applications and choose **Open**); or in a terminal:
   ```sh
   xattr -dr com.apple.quarantine /Applications/AlwaysBot.app
   ```
   A message that the app "is damaged" comes from builds before ad-hoc
   signing; the same command fixes it.
4. Start it. The welcome window offers a model on this computer (it finds
   the Ollama app or a Homebrew install and can start it), an API key for
   OpenAI, Anthropic or OpenRouter, or an installed coding agent.

The command line program is inside the app:
`/Applications/AlwaysBot.app/Contents/MacOS/alwaysbot`. Link it onto your
`PATH` to use `alwaysbot doctor`, `alwaysbot chat` and the rest:

```sh
ln -s /Applications/AlwaysBot.app/Contents/MacOS/alwaysbot /usr/local/bin/alwaysbot
```

### After an update the microphone hears nothing

The test build is signed ad hoc, not with an Apple Developer ID, so each
update looks like a different app to macOS. The microphone permission you
gave the old build then no longer matches, and macOS hands the new one
silence without asking again (Console shows tccd saying "Failed to match
existing code requirement"). Reset the permission, then start AlwaysBot
and allow the microphone when macOS asks:

```sh
tccutil reset Microphone dev.alwaysbot.desktop
```

### A model server on your network is not reached

macOS asks before an app may connect to other devices on your network. Allow
AlwaysBot under System Settings > Privacy & Security > Local Network. Servers
on the Mac itself need no permission, and `alwaysbot` in Terminal is always
allowed, so it can work there while the app is still kept out.

macOS remembers this permission by the app's signature, which the test build
does not have in a lasting form. If AlwaysBot is on that list, turned on and
still kept out after an update, quit it, take it off the list with the minus
button (macOS 27.2 or newer), start it again and allow it when macOS asks.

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
  on again in System Settings > Privacy & Security > Microphone. After an
  update, `tccutil reset Microphone dev.alwaysbot.desktop` makes macOS ask
  again ([why](#after-an-update-the-microphone-hears-nothing)).
- Nothing else. The pet finds other windows from the system's window
  list, which tells where windows are and which app owns them; their
  titles and contents are not read, so no screen recording permission is
  needed.

## What to report

When something is off, `alwaysbot doctor` and the output of the app started
from a terminal (`/Applications/AlwaysBot.app/Contents/MacOS/alwaysbot-desktop`)
help most. Say which Mac (Apple silicon or Intel) and which macOS version.
