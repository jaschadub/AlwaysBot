# Troubleshooting

Start with `alwaysbot doctor`. It checks the brain, the model, the voice,
talking over the bot and your notes folders, and ends with
a verdict: everything is in place, text chat is ready and voice is partly
or not yet set up (the lines marked `missing` say what each voice feature
still needs; push-to-talk needs only the Whisper model), or there are
problems that stop the bot from answering at all.

## Let doctor fix what it can

```sh
alwaysbot doctor --fix            # shows each repair and asks yes or no
alwaysbot doctor --fix --dry-run  # only lists them
alwaysbot doctor --fix --yes      # makes them all without asking
```

What it can repair by itself:

- Create AlwaysBot's folder and its `models` folder when they are missing.
- Write `config.toml` again when it holds settings this version does not
  know (or an old Claude Code command). The old file is kept beside it first,
  as `config.toml.bak-<date>-<time>`.
- Make private files yours only: `memory.db` and the Symbiont project's
  `.env` to mode 600, its `.symbiont/` folder to 700. Modes are only ever
  narrowed.
- Set up the Symbiont project (`alwaysbot symbiont init`) when the Symbiont
  brain is chosen and `symbi` is installed, or add the missing tokens to the
  project's `.env`.
- Download the configured model with `ollama pull <model>` when Ollama does
  not have it. That is several gigabytes, so it asks about it plainly.

It never deletes anything of yours. At the end it prints what it changed and
what is still up to you, with the command: another, older `alwaysbot` that
comes first on your `PATH` (it does not touch it), `sudo apt install
libgtk-layer-shell0` for pet mode on Wayland, installing Symbiont, a Whisper
model or a voice (see [Voice](voice.md)), and `alwaysbot wake train`. Run
`alwaysbot doctor` afterwards to see how everything stands.

## The bot does not answer, or the first answer is slow

- With Ollama, `doctor` says when the configured model has not been pulled
  yet (`ollama pull <model>`).
- Ollama unloads a model after five idle minutes, so the first reply after
  a break can take a minute. Set `OLLAMA_KEEP_ALIVE=-1` for the Ollama
  server; see [Brains and models](brains.md#a-local-model-no-symbiont).
- A model too large for your machine answers slowly; pick a smaller one
  from the table in [Brains and models](brains.md).
- With the Symbiont brain, `symbi up` must be running and have a model;
  see the next section.
- Esc stops a reply that is taking too long.

## Every answer takes too long

Start the app from a terminal with timings on to see where the time goes:

```sh
ALWAYSBOT_TIMING=1 alwaysbot-desktop     # or: ALWAYSBOT_TIMING=1 alwaysbot chat "hello"
```

Each step of a turn prints one line with the time since you stopped
talking (or sent a typed message):

```text
[timing]      0 ms  you stopped talking (2.1 s of speech, then 0.8 s of silence waited for)
[timing]    640 ms  speech recognized (38 characters)
[timing]    642 ms  message goes to the bot
[timing]    650 ms  prompt ready (3535 characters of instructions, 8 earlier messages); asking the brain
[timing]   1250 ms  claude has started up
[timing]   1900 ms  first words from the brain
[timing]   1950 ms  first sentence of the reply ready
[timing]   2300 ms  voice starts playing (speech took 350 ms to make)
```

What the lines usually point to:

- **A long gap before "speech recognized"**: speech recognition; see
  [Voice](voice.md).
- **"has started up" late** (coding agents): the agent loads its own
  setup on every message, including MCP servers and plugins you added to
  it. Fewer of those start faster.
- **"uses WebSearch" or "web_search"**: a search costs several seconds.
  The bot is told to search only for things that change.
- **A long gap before "first words"** with a local model: the model is
  loading or too large for your machine (see above).
- **"the answer was begun ... ms ago"**: the model
  [started while you paused](voice.md#starting-on-the-answer-early).
  "was for other words" means you went on, and it was asked again.
- **"speech took" over a second**: the voice is slow to make. Kokoro on
  a speech server is usually quicker than Piper, which starts once per
  sentence.

## Symbiont does not start or does not answer

- **"Failed to bind to 127.0.0.1:8080: Address already in use"**: another
  program, or an older `symbi up`, has the port. `ss -ltnp 'sport = :8080'`
  shows which; stop it or move Symbiont to other ports
  ([Brains and models](brains.md#ports)).
- **"No LLM API key found in environment, LLM invocation disabled"**: the
  runtime has no model, so the bot gets no answers. Run
  `alwaysbot symbiont init` again, or set the model in the project's `.env`
  ([Brains and models](brains.md#the-projects-env)).
- **"Failed to start CronScheduler: ... journal directory must be private
  and runtime-owned"**: Symbiont wants its `.symbiont/` folder readable only
  by you. `alwaysbot symbiont init` fixes it (or `chmod 700 .symbiont` in the
  project). Chat works without the scheduler.
- **"No embedding provider configured; using MOCK"**: harmless for
  AlwaysBot, which keeps its own memory and does not use Symbiont's search.
  **"Using OpenAI embedding service ... api.openai.com"** with a local model
  means Symbiont would send text for its search to OpenAI; run
  `alwaysbot symbiont init` again, which points it at your local server
  (`doctor` flags this).
- **"409 Conflict: The original outcome requires reconciliation"**, or in
  newer versions "the weather tool did not work": a tool call failed.
  Symbiont ends the whole request then, because it cannot rule out that the
  call did something, and never runs that request again. The next thing you
  ask is a new request and is not held up. AlwaysBot asks once more by
  itself when every tool it used only looks things up; after a tool that
  changes something it tells you to check first.
- **401 or 403 from Symbiont**: the tokens differ. Leave them to the
  project's `.env`, and `unset ALWAYSBOT_SYMBIONT_TOKEN
  ALWAYSBOT_SYMBIONT_API_TOKEN SYMBIONT_API_TOKEN` in shells where you
  exported other values.

## The bot is silent

- When the voice stops working, or there is none at start although you set
  one up, the bot says so once in its bubble and the chat, with why and how
  to fix it, and shows its replies as text. It looks for a voice again every
  15 seconds: start the speech server again (a stopped Kokoro container:
  `docker start kokoro`, or `alwaysbot doctor --fix`) and it speaks again
  without a restart, and says so.
- `doctor` says which voice will speak. With `voice.engine = "auto"` the bot
  uses Kokoro when the speech server answers, Piper otherwise, and then the
  system voice (always there on a Mac, `espeak-ng` on Linux when
  installed), so with none of them it stays silent. A downloaded Piper
  voice needs the `piper` program too; `doctor` says which one is missing
  and how to install it. See [Voice](voice.md#which-voice).
- Do-not-disturb turns the voice off. The moon button, `Ctrl+D` or
  `alwaysbot dnd off` turns it back on; check quiet hours in the
  configuration.
- The microphone button or `Ctrl+O` may have switched voice off. That choice
  is kept across restarts; press it again to switch voice back on.
- Without a voice the bot still hears you and answers in writing; `doctor`
  marks spoken replies as `missing`.

## It does not hear me, or wakes by itself

- Pick the microphone in your desktop's sound settings and leave
  `input_device` unset; see [Voice](voice.md#microphone-and-speakers).
- "The microphone is in use by another program" (ALSA's `Device or resource
  busy`, or `snd_pcm_prepare ... I/O error (5)`): a sound card named directly,
  such as `input_device = "plughw:CARD=B101,DEV=0"`, allows one program at a
  time. Under PipeWire or PulseAudio remove that line (`doctor` warns about
  it, and saving the settings puts the system default back) and choose the
  microphone in your desktop's sound settings. A busy named microphone is
  replaced by the default with a note.
- Lower `speech_level` under `[voice]` if it does not hear you; raise
  `wake_threshold` if it wakes by accident. Training the wake word again
  (`alwaysbot wake train`) in the room you use it in helps too.
- Set `ALWAYSBOT_AUDIO_DEBUG=1` to see what the audio libraries print about
  your devices.

## Talking over the bot does not work, or it stops by itself

Run `alwaysbot echo-test`. It measures the echo before and after canceling
in your room and suggests a `voice.talk_over_level`: raise it if the bot
stops by itself, lower it if it ignores you. Start the face from a terminal
with `ALWAYSBOT_VOICE_DEBUG=1` to watch the levels live. With a headset, or
when your desktop already cancels echo, turn `voice.echo_cancel` off. See
[Voice](voice.md#talking-over-the-bot).

## The window does not stay on top, or the hotkey does nothing

On Wayland the desktop decides both. [Wayland and Hyprland](wayland.md) has
the window rules, and a key bind for `alwaysbot-desktop --talk` that replaces
the hotkey.

## Pet mode does not start

The pet needs the layer-shell protocol on Wayland (Hyprland, Sway, KDE
Plasma; not GNOME) and `libgtk-layer-shell0`; on X11 a compositor. Without
them the simple window appears instead and says why. On GNOME, press
**Restart as a pet** there: the pet roams through XWayland. See [Pet mode](pet-mode.md).

If an older version left the face hidden after pet mode failed, run
`alwaysbot-desktop --show`, then `echo face > ~/.config/alwaysbot/desktop-mode`.

## No tray icon on GNOME

Stock GNOME shows no tray icons. The AppIndicator extension adds them:

1. Install it. On Debian, also install the Extensions app:
   `sudo apt install gnome-shell-extension-appindicator gnome-shell-extension-prefs`
   (Ubuntu already has the extension turned on).
2. Log out and back in. GNOME on Wayland only finds a new extension at login.
3. Turn it on in Extensions, where Debian lists it as "Ubuntu AppIndicators"
   (elsewhere "AppIndicator and KStatusNotifierItem Support"), or run
   `gnome-extensions enable ubuntu-appindicators@ubuntu.com` on Debian and
   Ubuntu (their package's name for it), or
   `gnome-extensions enable appindicatorsupport@rgcjonas.gmail.com` where it
   came from extensions.gnome.org.

Without it, `alwaysbot-desktop --show`, `--toggle-pet` and `--quit` do what
the tray menu does.

## "AlwaysBot is already running"

Only one AlwaysBot runs at a time, whichever copy of the program you start.
The message names the one that runs, with its process number: quit it (tray
menu, Quit, or `alwaysbot-desktop --quit` for the desktop app; Ctrl+C
for `alwaysbot face` and `alwaysbot listen`) and start again. A copy that
crashed never blocks the next start: the system lets go of its lock when it
ends, and `running.lock` in AlwaysBot's folder can stay where it is.

## Messages at startup

`Gtk-WARNING: gtk_window_set_titlebar() called on a realized window` and
`libayatana-appindicator is deprecated` come from the window and tray
libraries on every start and mean nothing is wrong.

## "I can't check current news from here"

With Claude Code, Codex, Cursor or opencode as the brain, the bot searches the web
only when the agent's own settings allow it. Run `alwaysbot doctor`: under
the brain it says which folder the agent starts in and whether web search
is allowed.

- **Claude Code:** a "Yes, and don't ask again" you gave inside a project
  only counts in that project. Allow search everywhere in
  `~/.claude/settings.json`:

  ```json
  { "permissions": { "allow": ["WebSearch", "WebFetch"] } }
  ```

  Or point the agent at the project whose permissions you want with
  `folder` under `[brain.claude_code]`.
- **Codex** searches by default; check that `~/.codex/config.toml` does
  not set `web_search = "disabled"`.
- **Cursor:** allow web search in its own settings.
- **opencode:** turn on its `websearch` tool (`OPENCODE_ENABLE_EXA=1`),
  and check that `permission` in `~/.config/opencode/opencode.json` does
  not set `websearch` or `webfetch` to `"ask"` or `"deny"`. A tool set to
  `"ask"` is refused, and the bot says which one it wanted.

Anything else you allowed the agent, such as commands or file edits, the
bot can do as well. See
[What a coding agent may do](brains.md#what-a-coding-agent-may-do).

## "I have no access to your notes"

`alwaysbot notes list` and `doctor` say whether each folder can be read and
how many notes it holds. See [Memory and notes](memory.md).

## A tool call is refused

Check the preset with `alwaysbot symbiont permissions`, restart `symbi up`
after switching, and make sure the runtime API token is in the project's
`.env` (`alwaysbot symbiont init` puts it there) so approvals can be
answered. See [Permissions](permissions.md).

Still stuck? Open an [issue](https://github.com/jaschadub/AlwaysBot/issues)
with the output of `alwaysbot doctor`.
