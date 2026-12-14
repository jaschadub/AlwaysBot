# Windows

> **Status: in progress, not released.** Windows support is being built on
> the `feat/windows` branch. It builds and its tests run on GitHub's Windows
> runners; nobody has tried it on a real Windows PC yet. Expect rough edges.

## What to expect

| Part | On Windows |
|---|---|
| Text chat, memory, notes, personality, do-not-disturb | Same as on Linux |
| Brains: Ollama, APIs, Claude Code, Codex, Cursor | Same as on Linux. Programs are found with their `.exe` or `.cmd` ending, also in the usual per-user folders (Ollama, npm, `~\.local\bin`) when `PATH` lacks them |
| The face window | Floats on top, see-through around the head; clicks outside the head and the chat go to the window underneath |
| Light and dark | Follows Settings > Personalization > Colors (app mode) |
| Tray icon | In the notification area; the app has no taskbar button |
| Hotkey (`voice.hotkey`, default `ctrl+alt+space`) | Should work; untested |
| Microphone, wake word, Whisper, echo canceling | Built in, untested on real hardware. Windows must allow desktop apps to use the microphone (Settings > Privacy & security > Microphone) |
| Spoken replies | Piper or a speech server as on Linux; without them the bot speaks with Windows' own voice, so it talks out of the box |
| Pet mode | Roams the screen's edges and floor; standing on other windows is not built yet. Big stunts wait for an idle desktop, as on Linux: Windows tells how long since the last key press or pointer move, never which key |
| Symbiont tools, `alwaysbot symbiont up` | Not available: Symbiont confines tools with Linux kernel features (Landlock), so Settings and the welcome window do not offer the Symbiont brain, as on a Mac. Use a local model (Ollama), an API key or a coding agent |
| Not on Windows yet | Muting during calls, noticing music, now-playing controls, start at login, clipboard help, screenshot questions, notifications, selected text, the pet on another display, the pet sweating under load; each says so when asked |
| Signed download | Not yet. The test installer is unsigned (see below) |

## Trying the test build

The build is for 64-bit Intel and AMD PCs with Windows 11. Windows 10 and
ARM laptops are not supported yet.

1. Open the [Windows workflow runs](https://github.com/jaschadub/AlwaysBot/actions/workflows/windows.yml?query=branch%3Afeat%2Fwindows),
   pick the newest green run and download `alwaysbot-windows-x64` at the
   bottom of its page (you need to be signed in to GitHub). Unzip it to
   get `AlwaysBot_<version>_x64-setup.exe`.
2. The installer is not signed, so Windows SmartScreen says "Windows
   protected your PC". Press **More info**, then **Run anyway**.
3. It installs for your user only, without administrator rights, into
   `%LOCALAPPDATA%\AlwaysBot`, and downloads Microsoft's WebView2 runtime
   first if this PC lacks it (Windows 11 has it).
4. Start AlwaysBot from the Start menu. The welcome window offers a model
   on this computer (it finds Ollama), an API key for OpenAI, Anthropic or
   OpenRouter, or an installed coding agent.

The command line program is installed beside the app as
`%LOCALAPPDATA%\AlwaysBot\alwaysbot.exe`. Add that folder to your `PATH`
to use `alwaysbot doctor`, `alwaysbot chat` and the rest.

Coding agents installed with npm (`codex.cmd`) are run through Windows'
command processor, which cannot pass every character safely; prefer an
agent's own Windows installer (`claude.exe`) where it has one.

## Building from source

Install [Rust](https://rustup.rs), Visual Studio Build Tools with the C++
workload, [CMake](https://cmake.org) and [LLVM](https://llvm.org) (for
Whisper's bindings), then in a Developer PowerShell:

```powershell
Remove-Item .cargo\config.toml   # Whisper's shipped bindings are for Linux and macOS
cargo build --release --locked
.\target\release\alwaysbot-desktop.exe
```

## Where files are

Settings, memory and models live in `%APPDATA%\alwaysbot\config` (set
`ALWAYSBOT_HOME` to use another folder). Elsewhere in these docs that
folder is called `~/.config/alwaysbot`. Files there are private to your
Windows account by default.

## What to report

When something is off, the output of `alwaysbot doctor` helps most. Say
which Windows version you have (Settings > System > About).
