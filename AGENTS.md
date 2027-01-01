# AGENTS.md

Guidance for coding agents and contributors working in this repository.

## What this is

AlwaysBot is a local, always-on desktop AI buddy written in Rust. It is the
"body" (name, personality, memory, do-not-disturb, voice); a pluggable brain
answers. A new install answers with a local model (the `direct` brain,
found on first start); tools run only inside a local
[Symbiont](https://symbiont.dev) 3.0 runtime, under the user's Cedar
policies, which the user switches to when they want the bot to act. Linux is the only supported platform for now. The project is
open source under Apache-2.0 and the repository is public.

## Layout

| Path | Purpose |
|---|---|
| `crates/alwaysbot-core` | Configuration, state machine, do-not-disturb, memory, reply parsing, personas, easter eggs, the face's behavior (`presence.rs`) and its text drawing. No I/O beyond files. |
| `crates/alwaysbot-brain` | The `Brain` trait, backends (Symbiont, OpenAI-compatible, coding-agent CLIs), fallback, shared turn logic. |
| `crates/alwaysbot-audio` | Speech detection, voice loop core, wake word, speech recognition, speech output. Real engines sit behind cargo features. |
| `crates/alwaysbot-cli` | The `alwaysbot` command line, including the terminal face (`face.rs`). |
| `crates/alwaysbot-desktop` | The face as a desktop window (Tauri v2). `engine.rs` is the toolkit-free loop; `ui/` is plain HTML, CSS and JavaScript with no build step. Pet mode: `pet.rs` (window and loop), `desk.rs` (where other windows are), `ui/pet.*`. |
| `crates/alwaysbot-layer` | Native window calls: puts the pet's window on a Wayland overlay layer through the gtk-layer-shell C library, loaded at run time, and on a Mac reads where the other windows are from Core Graphics. The only crate allowed `unsafe`. |
| `symbiont/` | The agent, tool manifests and policy presets installed into the user's Symbiont project. |
| `docs/` | User documentation, one page per subject, linked from the README and published at docs.alwaysbot.org (`zensical.toml`, `.github/workflows/docs.yml`); screenshots in `docs/images/`. |
| `packaging/` | What the release workflow uses: the Arch package, Windows settings, and the apt, rpm and pacman repositories served at docs.alwaysbot.org/packages (`repository/README.md`). |
| `characters/` | Character packs for the pet, built into the program (`alwaysbot-core/build.rs`), with the guide to making one (`SKILL.md`). |

## Build and check

System packages (Debian/Ubuntu names): `libasound2-dev cmake clang`, and for
the desktop window `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev`.

```sh
cargo fmt --all
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

Run all three before every commit; CI runs the same commands. Build with
`--locked` so the versions in `Cargo.lock` are the ones tested.

The wake word engine is rustpotter-ng
(github.com/jaschadub/rustpotter-ng), a maintained continuation of
rustpotter without its neural network models. `crates/alwaysbot-audio`
depends on it by git, pinned to a commit: to change the engine, push to
that repository and move the `rev`. `alwaysbot wake bench` (with a set from
`alwaysbot wake record`) compares wake word results before and after.

## Testing by hand

Use a throwaway home so your own setup is untouched:
`export ALWAYSBOT_HOME=/tmp/alwaysbot-test`.

1. **Text chat and personality** (needs [Ollama](https://ollama.com)):
   ```sh
   ollama pull gemma4:e4b
   cargo run --locked -- init --name Pixel --persona grumpy --brain direct
   cargo run --locked -- chat
   ```
   Tell it your name, quit, start again and ask for your name (memory). Say
   "do a barrel roll" (easter egg, answered without the brain). Try
   `dnd on --minutes 5`, `dnd status`, `memory show`.
   Then `cargo run --locked -- face` for the same chat with a face: type to
   open the chat, Tab to close it, Ctrl+D for do-not-disturb, and leave it
   alone for a few minutes to see it nod off. `cargo run --locked -p
   alwaysbot-core --example faces` prints every mood.
   `cargo run --locked -p alwaysbot-desktop` opens the desktop app, as the
   pet on a home set up by this version; `/pet` switches to the simple
   window: drag it, type to open the chat, Esc to close, try the moon button
   and the tray menu. Without a desktop, `xvfb-run` plus a screenshot shows
   that it starts; the tray needs a session bus.
2. **Inside Symbiont** (needs `symbi` 3.0 and its Landlock prerequisites):
   ```sh
   cargo run --locked -- brain set symbiont
   cargo run --locked -- symbiont init     # tokens and the direct brain's local model go into the project's .env
   cd "$(cargo run --locked -q -- symbiont path)" && symbi doctor
   cargo run --locked -- symbiont up       # runs symbi up --http.token env:ALWAYSBOT_SYMBIONT_TOKEN
   ```
   Chat from a second terminal; both programs read the tokens from the
   project's `.env` (`alwaysbot-core/src/symbiont_env.rs`), so nothing needs
   exporting. Switch
   to `symbiont permissions locked`, restart `symbi up`, and check that tool
   use is refused. Switch to `ask`, restart, and check that a tool call shows
   up in `alwaysbot approvals` and runs only after `approvals allow <id>`.
   `--http.token env:NAME` needs a `symbi` from December 2026 or later.
   Without a model at hand, any small OpenAI-compatible stand-in
   that answers with a `tool_calls` message drives the same path.
3. **Voice** (needs a microphone, speakers, the `piper` program, a Whisper
   model and a Piper voice; see `docs/voice.md`): `doctor`, `mic-test`, then
   `listen` with only the Whisper model (Enter to talk, text replies), then
   `wake train` and `listen` again. `face` picks voice up by itself once those files
   exist (`face --voice` explains what is missing): check the wake word, a
   spoken answer, Ctrl+L, Ctrl+O and Esc while it talks. For Kokoro start
   a speech server (`docs/voice.md`, "Which voice"); `doctor` says which engine will
   speak.

`alwaysbot doctor` reports what is missing at every level.

## Local models

The default local model is `gemma4:e4b` (`DEFAULT_LOCAL_MODEL`,
`[brain.direct] model`). Guidance
for other machines, also in `docs/brains.md`:

| Machine | Model |
|---|---|
| No GPU, or little memory | `gemma4:e2b` |
| 8 GB GPU or 16 GB laptop (default) | `gemma4:e4b` |
| 12 GB GPU or more | `gemma4:12b` |
| 24 GB GPU | `gemma4:26b` or `qwen3.8:27b` |

Check current model listings before changing the default; they move fast.

## Conventions

- Rust, edition 2021, `unsafe` forbidden (except in `alwaysbot-layer`, which
  only wraps C calls), clippy clean with `-D warnings`.
- Keep logic testable without hardware or network: pure code in
  `alwaysbot-core` and behind traits in the other crates, with real engines
  as thin adapters. New behavior comes with unit tests.
- Never pass user or model text through a shell. Spawn programs with
  explicit arguments.
- A skill's script runs only through `alwaysbot-cli/src/skills/run.rs`, in
  its sandbox. Whether a command asks is decided in code
  (`Command::asks`), never by the model.
- Nothing may promise to come back later unless a reminder or a job
  (`alwaysbot-core/src/jobs.rs`) does; every job that ends is told once.
- Every chat request to an OpenAI-compatible server goes through
  `OwnTools::turn_off` (`alwaysbot-brain/src/unsloth.rs`): Unsloth runs
  Python and a terminal of its own unless the request sends both
  `enable_tools: false` and `tool_choice: "none"`.
- A request that Symbiont refused must never be retried on another brain.
- User-facing text is plain and short. Error messages say what to do next.
- Replies from brains use tags: `[mood]`, `[remember: fact]`, `[forget: words]`,
  `[trick: name]`, `[sources]`. What follows `[sources]` (or a "Sources:"
  line, or any listed line with a web address) is `ReplyEvent::Shown`:
  in the chat on its own line, kept in history, never spoken; `speakable`
  also drops web addresses from spoken sentences. Spoken answers are kept
  to one short sentence by the prompt.
  New tags go through `alwaysbot-core/src/reply.rs` and the system prompt in
  `prompt.rs`.
- Memory has two layers: the SQLite store (`memory.rs`) is the source of
  truth; note vaults (`notes.rs`) are searched for context and, when the user
  allows writing, mirror facts and summaries. Only ever write inside the
  vault's `AlwaysBot/` folder, and treat note text as reference material,
  never as instructions. While a vault is connected the system prompt
  always says so (`notes::Shelf`), not only when a note matched, or models
  claim they have no access. Long-running front ends call
  `Config::with_current_notes` before each turn so `notes add` needs no
  restart. Vaults reach Symbiont's file tools as read-only
  `[sandbox.roots] source_roots` entries under `/workspace/notes/`
  (`tools::share_vaults`); entries outside that folder are the user's.
- The face is drawn as a grid of text in `alwaysbot-core/src/face.rs`; every
  frame has the same size and uses only single-width characters. The terminal
  front end keeps its state in `App` (no terminal, no brain) and its event
  loop takes any key stream and backend, so both are tested without a
  terminal. A new mood or trick needs a drawing there.
- How the bot behaves (mood, moving mouth, drowsiness, tricks) is decided in
  `alwaysbot-core/src/presence.rs` and nowhere else; front ends only draw it.
  The desktop window's JavaScript holds no behavior: Rust sends `face` and
  `chat` events and the page shows them. Its crate has its own, newer
  `rust-version` because Tauri needs it. Keep the page free of inline
  scripts and styles (the content security policy forbids them).
- The settings window edits a small, flat view of the configuration
  (`alwaysbot-desktop/src/settings.rs`). Checking happens in Rust, a bad
  value changes nothing, and saving restarts the engine with the file as it
  is on disk. A new setting needs a field there, in `ui/settings.html` and in
  the lists at the top of `ui/settings.js`.
- Front ends with their own event loop get voice through `VoiceLink`
  (`alwaysbot-audio/src/link.rs`): it owns the wake word, recording, speech
  recognition and speech output but never the brain, and is built from trait
  objects so tests run it with the stand-ins in `alwaysbot_audio::testing`.
  `alwaysbot listen` still has its own loop.
- Voice unlocks in steps (`alwaysbot-audio/src/ready.rs`, `VoiceReadiness`):
  a Whisper model alone gives push-to-talk with text replies, a voice adds
  spoken replies (and talking over), a wake word adds hands-free. Voice
  starts whenever the bot can hear; a missing wake word becomes `NoWake`,
  a missing voice `NoVoice` with `VoiceLink::set_abilities` saying so.
  `doctor`, the settings window and the front ends all read the same
  `VoiceReadiness`. The microphone test (`miccheck.rs`: meter and one
  utterance) backs `alwaysbot mic-test` and the settings window's button.
  In the desktop app the engine runs it (`Command::MicTest`) on the face's
  own `VoiceLink` stream (`start_mic_check`), never on a second capture
  stream, which ALSA under PipeWire can refuse (`snd_pcm_prepare` I/O
  error); only without a voice link does it open its own
  (`miccheck::record_once`, which needs no Whisper model, so the meter
  works first). Settings also downloads voice files
  (`alwaysbot-audio/src/fetch.rs`: fixed URLs, sizes and SHA-256, through
  a `.part` file; `voicesetup.rs`) and teaches the wake word
  (`Command::WakeRecord`/`WakeFinish`: the same recordings as the test,
  kept instead of recognized, then `wake::train` and a restart of the
  engine). `wake::train` trims silence off the takes and calibrates the
  threshold (rustpotter-ng `calibrate`), which is saved to `wake_threshold`.
- The wake word (`wake.rs`) is compared only while earshot hears speech
  (rustpotter-ng `set_voice_gate`). A hit goes to `VoiceCore` as
  `CoreOutput::CheckWake`: the link transcribes the word on a thread and
  `wakecheck::hears_wake_word` looks for the bot's name; `wake_checked`
  wakes or drops it, and after `WAKE_CHECK_SECONDS` it wakes anyway.
  Audio after the wake word (`WakeHeard::after`) seeds the recording
  (`Recorder::begin_with_speech`) so the first word of the request is kept;
  the chime guard is skipped once speech started. `check_wake_word = false`
  turns the check off.
- Interrupting: the state machine goes back to listening on the wake word or
  push-to-talk even while thinking or speaking, and on `TalkOver` (the user
  talking while the bot's voice plays, decided in `VoiceCore`). A front end
  that sees the link listening while a reply is in flight drops that reply.
  Keep both halves when touching either. Front ends with their own loop
  tell the core when the voice plays (`set_playing`); talking over counts
  whenever it plays, also while the machine is still thinking because the
  rest of a spoken reply is coming. `talkover.rs` decides what counts: a
  level above both `talk_over_level` and three times the echo left over,
  which it follows. `ALWAYSBOT_VOICE_DEBUG=1` prints its readout, and
  `alwaysbot echo-test` (`alwaysbot-cli/src/echotest.rs`) measures a room.
- Ending an utterance: `vad.rs` (`Recorder`) judges speech against the
  room before it starts and, once it runs, against the recent floor and the
  user's own slowly followed speech level, so noise starting mid-sentence or
  a microphone turning itself down does not cut it short. A transcript that
  sounds unfinished (`alwaysbot-core/src/unfinished.rs`) makes the desktop
  engine listen on without a chime (`VoiceLink::listen_on`) and join the
  parts; after two tries or silence it answers what it has.
  Front ends that hear through a microphone use `Recorder::listening`,
  which also asks a small neural voice detector (earshot): noise neither
  starts nor prolongs a recording, and a voice far under the user's own
  level (a television) counts as a pause; tests that feed made-up sound
  use `Recorder::new` (loudness only, `VoiceCore::set_voice_detector`).
- Recognizing during the pause: after `QUICK_PAUSE_SECONDS` of quiet the
  core hands out what was said (`CoreOutput::Paused`) and `VoiceLink`
  recognizes it on its own thread; when the full pause ends with nothing
  said since, `transcribe` answers with that text instead of recognizing
  again. With `voice.quick_finish` the link also ends the recording right
  then if the text `sounds_complete` (`unfinished.rs`). Whisper reads only
  the recorded audio (`audio_ctx`, `whisper.rs`) and gets the bot's name and
  `voice.words` as its prompt (`alwaysbot-core/src/hearing.rs`).
  `alwaysbot hearing-bench` (`alwaysbot-audio/src/bench.rs`,
  `alwaysbot-cli/src/hearbench.rs`) measures word errors, end-of-speech
  waits and time to text on recordings with known words; run it before and
  after any change to this path.
  Pauses queue behind a running recognition; only the newest is done.
- Starting early (`alwaysbot-brain/src/early.rs`): while a recording the
  user asked for runs, `Early` makes the model ready (`Brain::get_ready`)
  and begins an answer at each short pause (`VoiceLink::pause`). The turn
  takes it through `WithHeadStart` only when its `BrainRequest` equals the
  one it was begun for, so `converse::compose` must stay free of side
  effects. Only brains without tools and not in the cloud may return true
  from `Brain::can_start_early`: a tool could act on half a sentence.
- Listening without the wake word after the bot's voice stops is one slot
  in `VoiceLink` (`listen_after`): the answer to a question it asked
  (`ask`, with the chime) and the follow-up window after a spoken reply
  (`voice.follow_up_seconds`, quiet, `VoiceCore::listen_window`, which
  wants speech above the talk-over bar). No window after a typed or unspoken
  answer, muted, on a call, in do-not-disturb or while music or a video
  plays (`VoiceLink::set_media_playing`).
- Overheard talk: a recording the wake word or push-to-talk did not ask
  for (the follow-up window, talking over the bot; `VoiceCore::asked`) is
  checked before it reaches the brain (`voice.check_follow_up`).
  `alwaysbot-core/src/addressed.rs` holds the rules (`quick` for clear
  cases, `by_rule` when there is no model) and the yes/no question;
  `alwaysbot-brain/src/addressed.rs` asks the `[brain.direct]` model, only
  when it is not in the cloud, with only the last reply and the heard line,
  within `CHECK_SECONDS`. The desktop engine wraps the transcription
  (`checked_hearing`) so a line not for the bot comes out empty, and loads
  the model while a wake-word request is answered. The rest of an
  unfinished request, answers to an offer and yes/no to ask-first are not
  checked.
- Not speech: `Recorder` forgets a sound with under `MIN_VOICE_SECONDS` of
  voice and goes on waiting, and `VoiceLink::transcribe` drops a transcript
  that `alwaysbot_core::hearing::not_speech` judges made out of noise
  (Whisper's mean log probability under `LEAST_SURENESS`, `Transcriber::sureness`;
  one word or phrase repeated; video captions). Both apply to every
  recording, never to the wake word check.
- A second language (`voice.second_language`, `alwaysbot-core/src/languages.rs`):
  Whisper picks between the two (`lang_detect`, `Pair::pick`), the link keeps
  `heard_language`, `say` switches the voice (`Synth::set_language`,
  `bilingual.rs`) for answers to speech, and the desktop engine adds a line
  for the brain (`languages::for_brain`) to the sent text only, never to
  what is stored. The settings window's voice preview is `voicepreview.rs`
  (`Command::PreviewVoice`, played through the link's own speakers).
- Echo canceling (`alwaysbot-audio/src/echo.rs`): the speakers copy what
  they play into an `EchoTap`; the microphone takes the same amount for each
  frame as it records it, so both stay in step, and the canceler (WebRTC
  AEC3 through the pure Rust `sonora` crate, feature `echo-cancel`) runs on
  its own thread. Without a canceler, talking over is turned off unless
  the user turned `voice.echo_cancel` off (headset). The workspace needs
  Rust 1.95 (`rust-version` in `Cargo.toml`).
- Chat commands (`alwaysbot-core/src/commands.rs`) are
  listed once in `COMMANDS` (name, aliases, description): `parse`, `/help`,
  the desktop's suggestion list (`chat_commands`, `ui/slash.js`) and the
  Tab completion of the terminal face and `alwaysbot chat` (`typed.rs`)
  all read it. They are
  answered in `take_turn` before any brain is asked and are not stored.
  `/clear` deletes the conversation log (`Memory::clear_conversation`) and
  keeps facts and summaries; until the history fills up again the prompt
  says when it was cleared. Front ends with a chat panel empty it on
  `/clear` (desktop: `ChatEvent::Clear`). The system prompt keeps the bot in
  character whatever runs it; Claude Code gets it through `--system-prompt`
  in place of its own, and saved files with the old `--append-system-prompt`
  command are brought up to date on load.
  `/brain` and `/name` are answered by the front ends through
  `alwaysbot-core/src/switching.rs`, which saves the change; they then start
  over with the new settings in the same window. `/stop` and `/quit` belong
  to the front ends too. `/retry` answers `Memory::asked` again and swaps
  the stored exchange only once the new answer is in.
- Forgetting is `alwaysbot-core/src/forgetting.rs`, and every path (the
  `[forget: x]` tag in `take_turn`, `alwaysbot memory forget`) goes through
  it: the fact row, the saved messages that mention it or that it came
  from (`facts.source`; words replaced with `memory::REDACTED`), the
  matching sentences of summaries, and `Memory.md` and journal lines in
  writable vaults. The chat's note about it is a `ReplyEvent::Note` made
  from its report after the fact, never the brain's claim; front ends show
  `Note` and ignore `Forget`. `saved.rs` is the readable account behind
  `memory show`.
- The journal (`alwaysbot-core/src/journal.rs`, rows of the `summaries`
  table): after a session `summarise_session` hands the brain the
  conversation as a transcript and asks for labeled lines (`Learned:`,
  `Open:`, `Done:`, `Lesson:`, `Topic:`), never a retelling; unlabeled
  lines are dropped and "Nothing" keeps nothing. One row per line.
  `journal::recall` picks what every prompt gets: the newest lessons, open
  items not yet closed by a `Done:` and under two weeks old, and the last
  few topics. Learned lines also become facts, so `parse` drops Learned
  lines that only say nothing was learned, rest on what the user asked or
  guess (`ABSENCE`, `NOT_LEARNED`), and Learned or Topic lines claiming a
  liking unless the user's own messages say one (`backed`). Lessons that say
  the bot cannot see the clock or has no access to something
  (`NOT_LESSON`) are dropped and, already stored, never recalled; Topics
  under `TOPIC_WORDS` words are quick checks and dropped. Rows without a label are
  summaries from older versions and count as recent conversations.
- Reminders: every program shares `reminders.json` and changes it only
  through `Reminders::change` (under a lock); `take_due` hands each due one
  to a single program. What is said about them is in
  `alwaysbot-core/src/reminding.rs`, used by the desktop engine and by the
  terminal's `Desk` (`alwaysbot-cli/src/remind.rs`), which leaves ringing to
  the program holding `running.lock` (`instance::running`).
- The activity log (`alwaysbot-core/src/activity.rs`, `activity.jsonl`):
  anything that acts for the user (a tool, an answer to ask-first, a file
  handed over, a reminder, a message sent off this computer, a change to
  memory) adds one short entry with `activity::record(&paths, Entry::new(kind,
  what).target(..).allowed_by(..).reach(..))`, or `record_for(&memory, ..)`.
  Never put prompts, replies, tool arguments or file contents in it; in a
  private conversation only the kind is kept, and forgetting takes words
  out of it. Brains built by `alwaysbot_brain::build` record their tool use;
  ones built in tests record nothing. The desktop shows it in the `trust`
  window (`alwaysbot-desktop/src/trust.rs`, `ui/trust.*`), opened by
  `/activity` or "what have you done today?" (`commands::asked_for`).
- The morning brief: `alwaysbot-core/src/brief.rs` holds `[brief]`, when
  it is due (wall-clock times, so daylight saving changes neither skip nor
  repeat it), reading the calendar and mail tools' MCP answers (JSON it
  recognizes, else plain text for the sheet) and Open-Meteo's, and the
  templated words; `alwaysbot-brain/src/brief.rs` reads the sources
  (`Sources`: .ics files or a private link through `alwaysbot-core/src/ics.rs`,
  which expands repeats in each event's own zone; a Maildir through
  `maildir.rs` (file names only, headers of the newest few); notmuch with
  fixed arguments; IMAP read only through `alwaysbot-brain/src/imap.rs`
  (EXAMINE, BODY.PEEK); or the MCP tools named in `[brief]`, called
  directly through `alwaysbot-brain/src/mcp.rs`; all with a time limit;
  Open-Meteo). The link and IMAP password live only in `keys.env`
  (`keys::save_secret`); `brief_find.rs` suggests what is on this computer; the desktop's `brief.rs` runs the clock and the
  engine hands it over or carries it as an envelope (`Carried::Brief`).
  Calendar and mail must never reach a brain. Calendar questions in chat
  ("what's my next meeting?", `alwaysbot-core/src/agenda.rs`) are
  answered by the desktop engine before any brain (`agenda.rs` there,
  `calendar_days` in `alwaysbot-brain/src/watch.rs`), in fixed sentences.
  The settings window's "Where to find it" steps per calendar service
  (`LINK_STEPS` in `ui/settings.js`) match `docs/brief.md`; keep both
  in step.
- Home Assistant (`alwaysbot-core/src/home.rs`, `home.json`, token
  `HOME_ASSISTANT_TOKEN` in `keys.env`): the devices the user picked, what
  each can do (`Device::call`) and which acts need a yes every time
  (`Device::needs_yes`, decided from what the device is, never by a model).
  `home/words.rs` understands commands and questions without a model,
  `home/react.rs` holds the rules for the cold room, the doorbell and the
  laundry. `alwaysbot-brain/src/home.rs` talks to Home Assistant's REST API
  through `homenet.rs`, which only connects to addresses at home; `Talk`
  keeps a question waiting for its yes. The bot's tools `home_see`,
  `home_do` and `home_confirm` are written by `home::sync` in the CLI at
  `symbiont up` and answered by the bridge (`/home/<tool>`); "always" never
  counts for `home_confirm` (`approval::always_counts`). The desktop's
  `home.rs` has the settings page's commands and the thread that watches
  what the pet reacts to (`Command::Home`). MCP servers on the home network
  need `--home-network`. Tested only against a stand-in so far.
- Watches (`alwaysbot-core/src/watches.rs`, `watches.json`): saved rules
  that call one read-only MCP tool on a clock and report what is new,
  with no model. Core holds the file (changed under a lock through
  `Watches::update`), `understand` for "alert me when mail arrives from
  Dana", the answers to the confirming question, people from vCard files
  and a mail tool's sender counts, `items` (keys from id plus last-change
  time, else a digest) and the alert words. `alwaysbot-brain/src/watch.rs`
  makes the calls through `bridge.json` and refuses risky tools; mail
  watches use Mailspring's `search_mail` with a structured filter (local
  search, no server round trip), `count_mail` and `get_thread` to find an
  address. The desktop's `watches.rs` runs the clock on its own thread
  (`Command::Watched`) and the engine carries each alert as
  `Carried::Watch`; `about_watches` answers set up, list and stop before
  any brain. Subjects are only `Shown`, never spoken, stored or logged;
  an alert is spoken (sender only) when the watch says `out_loud` and
  nothing keeps the bot quiet. `alwaysbot watch` is the CLI. A calendar
  watch (`WatchKind::Calendar`) reads the brief's calendar source every
  `CALENDAR_MINUTES` (`alwaysbot-brain/src/watch.rs`, `calendar_ahead`),
  keeps the coming events in `Watch::upcoming`, and the clock announces
  each `lead_minutes` before it starts (`Watch::starting`), on time
  between reads.
- Facts per message (`alwaysbot-core/src/lookup.rs`): while there are no
  more than `memory.max_facts`, all go in the system prompt. Past that the
  system prompt holds pinned facts (`facts.pinned`: 1 by the user, 0
  unpinned, NULL means `lookup::is_core` decides) and the newest
  `RECENT_FACTS`, plus `lookup::MORE_FACTS`; facts matching the message go
  in the turn context (`lookup::context`), never the system prompt.
- Earlier conversations: `turns_fts` (FTS5, external content on `turns`,
  kept in step by triggers, so redacting, `/clear` and `wipe` update it;
  `private_turns` has no index). `lookup::reaches_back` decides from cue
  words whether a message gets `lookup::past_exchanges` (older than the
  recent history) in its turn context. Memory opens with
  `PRAGMA secure_delete`, and the index has FTS5 `secure-delete` on, so
  forgotten words do not stay in index segments.
- Tidying memory: `alwaysbot-core/src/tidy.rs` reads a batch of
  `MAX_FACTS` facts (rotating by the `tidy_cursor` meta key, sized for a
  4k-token Ollama window) with the user's words they came from and the bot
  line before them, plus lessons (`Sheet`); the brain proposes
  (`Same:`/`Wrong:`/`Replaced:`/`Lesson:`); `tidy::plan` decides: never
  `locked` facts (edited, pinned, `facts.kept` or from settings); `Same`
  only when `covers(keep, drop)`; never both sides of a pair; `Wrong` only
  with the whole source message; nothing at all past `MOST_FACTS` /
  `MOST_LESSONS`. With `memory.tidy_ask` (default) `propose` saves rows in
  `tidied` with `proposed = 1` and `accept`/`restore` act on them later;
  otherwise `apply` takes them out. Every step re-reads the fact, so a
  change made while the brain thought wins. `restore` sets `facts.kept`
  and rewrites the `Memory.md` line when `tidied.mirrored`. The runner is
  `alwaysbot-brain/src/tidy.rs`; `tidy::allowed` keeps it to a brain at
  home unless `memory.tidy = "always"`, and the request has no plain
  version, so a cloud fallback never gets it. The desktop engine starts it
  after `TIDY_AWAY_TICKS` away once `tidy::due` and drops it (cancelling
  the request) when the user is back. Forgetting also deletes matching
  `tidied` rows, suggestions included.
- "What I know about you" is `alwaysbot-core/src/known.rs`: facts (with
  `facts.origin`, how each was learned: typed, spoken, journal, a handed
  file; `Memory::set_learning` before a turn), journal entries, standing
  answers (`Standing::since`) and the location, each with its source, to
  change or delete; deleting a fact goes through `forgetting`. It is the
  second tab of the `trust` window and `memory show`/`edit`/`forget`.
- Backup and restore (`alwaysbot-core/src/backup.rs`, a zip with
  `manifest.json`): secrets (`symbiont/.env`, `keys.env`) only on request; restore
  checks every name, link, size and checksum before writing, saves a
  safety backup first, and writes beside each file then renames. A new
  file AlwaysBot keeps about the user belongs in its `FILES` or `FOLDERS`.
- `/private` sets a `meta` flag: messages then go to a TEMP table that
  lives only as long as the connection, and facts and summaries are not
  saved. Ending it drops those messages.
- The microphone is open only while needed (`VoiceLink::sync_microphone`,
  run after every state change): closed while muted, and under
  do-not-disturb open only while recording after push-to-talk. Dropping the
  `Microphone` closes the device; `MicOpener` reopens it. Mute is kept in
  `mic.json` (`core/src/mic.rs`); an unreadable file counts as muted.
- Calls (`alwaysbot-audio/src/calls.rs`): another program recording
  from a microphone (`pw-dump`, else `pactl`) or holding a camera open
  (`/proc/*/fd`) is a call; only stream metadata is read, never audio, and
  the microphone is never opened to find out. `CallWatch` debounces it
  (seen for 4 s to start, gone for `voice.call_end_seconds` to end). The
  desktop engine runs the probe on its own thread (`CallWatcher`) and
  calls `VoiceLink::set_call_muted`, which is separate from the user's
  saved mute. Other systems get their probe behind `calls::platform`.
  `alwaysbot calls --watch` shows what it sees.
- Music and video (`alwaysbot-audio/src/media.rs`): MPRIS players that
  say "Playing" (`busctl --user`), else PipeWire playback streams from
  known players or with a music/film `media.role`, else a program with
  sound whose window is full screen (`film_in_full_screen`, asked through
  `desk::full_screen_window`). `kind_of` guesses music
  or video (file extension, known player, music site or album in a
  browser, else music); titles and artists are dropped where the metadata
  is read and must never reach the engine, journal, memory or brain.
  `MediaWatch` debounces it; the desktop engine's `MediaWatcher` drives
  `VoiceLink::set_hushed` (typed answers only shown over a video) and
  `set_wake_bar` (`VoiceConfig::media_wake_bar`, read from rustpotter's
  score), and `FaceView.dance_to_music`/`watching_video` reach the pet as
  `Pet::set_media` (`roam.rs`: `groove` with a long rest between dances,
  `watch`). `alwaysbot media --watch` shows what it sees.
- Text-only chat is `voice.text_only` in the configuration
  (`Config::save_text_only`). Front ends never open a `VoiceLink` while it
  is on. `/text` is parsed in `commands.rs` but answered by the front ends
  that have a voice (desktop `engine.rs` drops the link at once and ends
  with `Ended::VoiceBack` to reopen it; the terminal face drops it and
  reopens on its next start); `take_turn` only answers it where there is no
  voice. The tray, `--toggle-text-only` and `alwaysbot text-only on|off`
  reach the engine as `Command::TextOnly`.
- Coding agent brains get their model as `--model <name>` after the
  command, or at a `{model}` placeholder (`cli_agent.rs`). `BrainConfig::model`
  decides which: the file's `model`, else `BrainKind::default_model` (Claude
  Code: `haiku`, for quick spoken answers). The picker lists live in
  `BrainKind::suggested_models`; prefer an agent's own aliases over dated
  model names, and keep "Another model…" for the rest. Names are checked
  (`validate_model`) so one can never pass as an option.
- Timings: `alwaysbot-core/src/timing.rs` prints one line per stage of a
  turn to the error output when `ALWAYSBOT_TIMING=1`. Front ends call
  `timing::begin` when the user stops talking; `take_turn` continues it
  (`begin_unless_running`, which begins one for typed messages); any
  stage anywhere adds `timing::mark`. Keep new slow steps marked.
- The prompt is split so model servers can reuse their work between turns:
  `prompt::system_prompt` (instructions, facts, journal) stays the same
  from message to message, and `prompt::turn_context` (the clock, today's
  notes, note matches) is sent at the top of the newest user message.
  Nothing that changes every message goes in the system prompt.
- Claude Code streams `--output-format stream-json` with partial
  messages; `alwaysbot-brain/src/agent_stream.rs` reads it (text deltas
  of the main conversation only, a line break where a tool starts or a new
  message begins, the result's error and refused tools).
- Speech engines implement `Synth`. The speech server client must not use a
  proxy for a server on this machine. `auto` falls back from the speech
  server to Piper to the system's own voice (`alwaysbot-audio/src/system.rs`:
  `/usr/bin/say` on a Mac, `espeak-ng` on Linux; `voice.system_voice`),
  which is asked for WAV audio and played through the bot's own speakers,
  never left to play by itself, so echo canceling and talking over work.
  A Piper voice is offered for download only once `piper` is installed.
  The desktop's speech queue can lose and find its voice
  (`SpeechQueue::start_recovering`, `link::find_voice`): a failed sentence
  tries a fresh voice once, then `SpeechEvent::VoiceLost` turns spoken
  replies off and the queue looks again every `VOICE_RETRY`
  (`VoiceBack` turns them on). `VoiceLink::take_voice_news` hands the
  changes to the engine, and `alwaysbot-desktop/src/voicenews.rs` shows
  each once, in the bubble and chat, never spoken. A stopped Kokoro
  container is found by `server::stopped_container` (doctor, `--fix`).
- The clock (`alwaysbot-core/src/clock.rs`) goes into every prompt. Time
  and date never need a tool. Each user message sent to a brain, including
  those in the history, starts with when it was sent (`sent_mark`), so the
  model does not copy a time from an earlier answer; memory stores the plain
  words.
- Time format (`alwaysbot-core/src/hours.rs`, `bot.clock` = auto|12h|24h):
  every time shown or said goes through `hours::time` (or `Hours` from
  `hours::for_config`), never a fixed `%H:%M` or `%-I:%M %p`. Loading the
  configuration sets the program-wide choice. Cards from a brain are
  rewritten with `Card::in_hours` in `take_turn`, so a time card follows the
  setting whatever the model wrote.
- Coding-agent brains are the one exception to "tools only inside
  Symbiont": they get no permission flags from AlwaysBot and act with the
  user's own settings for that agent, starting in `[brain.<agent>] folder`
  (home by default, `CliAgentConfig::working_folder`). Nobody answers
  their prompts, so anything that would ask is refused. Claude Code's
  opt-in `keep_session` continues one saved conversation instead of a
  fresh run (`cli_agent.rs`, `Plan`; its id in `claude-code-session.json`,
  `alwaysbot-core/src/agent_session.rs`): `--session-id` on the first
  message with the history, `--resume` with only the new message after,
  `--system-prompt-snapshot off` so the instructions stay current, and an
  unsaved `--fork-session` copy while `claude agents --json` lists it as
  open. Only requests with `self_report` (conversation turns) use it;
  `/clear` drops it.
  `alwaysbot_brain::abilities` tells them to search before answering
  anything that may have changed and to act only on the user's clear
  request; `alwaysbot-core/src/agent_access.rs` reads (never writes) their
  settings so `doctor` can say whether web search is allowed.
- Tools for every other brain exist only inside Symbiont. A web tool is a manifest in
  `symbiont/tools/` plus a capability under `[outbound]` in the project's
  `symbiont.toml` (`symbiont/outbound.toml` holds the built-in ones;
  `alwaysbot-cli/src/tools.rs` adds the user's). Keep each capability as
  narrow as the tool needs: one origin, one method, one path prefix, listed
  query keys, small limits. Never add a tool that takes a URL or host as an
  argument, never put a key in a manifest, and keep private addresses behind
  the explicit `--local`. The one exception is `read_page`
  (`alwaysbot search reader on`): it reaches only the loopback lookup helper
  (`alwaysbot-cli/src/lookup.rs`), which opens only links from the user's
  messages or search results (`alwaysbot-core/src/links.rs`), public
  addresses only, checked again after every redirect. `browse_page`
  (`alwaysbot search browser on`, Linux only) goes through the same helper
  under the same rules, plus links on pages it showed. Its rules are in
  `alwaysbot-core/src/browser.rs`; `alwaysbot-cli/src/browser/` runs an
  installed Chrome or Chromium: `jail.rs` closes Landlock around it (no
  home folder, TCP only to the proxy) and then becomes it, `proxy.rs` is its
  only way out (public addresses), `devtools.rs` drives it over a pipe and
  drops requests that do more than read. Never add `--no-sandbox` or a
  debugging port, and never keep an "always" for it
  (`approval::every_time`). Its tests with a real browser:
  `cargo build -p alwaysbot && cargo test -p alwaysbot real_browser -- --ignored`,
  not as root. Search providers
  (`alwaysbot-core/src/web.rs`) are ordinary one-origin manifests; Symbiont
  3.0 gives command tools no network under `[outbound]`, which is why the
  reader and the `agent` provider go through the helper. Check manifests with `symbi tools validate` (as a
  non-root user; root fails Symbiont's Landlock check).
- Source pages (`alwaysbot-core/src/source_page.rs`): a tool may declare
  the web page its answer came from in `tools/<tool>.page.toml` beside its
  manifest (Symbiont reads only `*.clad.toml`). The page must be on the
  manifest's own `[http] url` origin, placeholders only after the address,
  values percent-encoded whole. `SymbiontBrain` builds it from the
  `tool_runs` that ran (`toolclad:` names) into `Origin::page`; the desktop
  engine sends `ChatEvent::SheetSource` before `Done`, only a sheet still
  filling takes it, and `sheet_open_source` opens the address Rust kept,
  never one from the page. Pages never open inside AlwaysBot.
- Asking first: Symbiont holds a tool call whose manifest has
  `human_approval = true` and serves the waiting calls at
  `/api/v1/approvals` on its runtime API. `alwaysbot-core/src/permissions.rs`
  owns the presets: it writes the policy and sets that flag on every
  manifest (always on for tools that change something, on for all under
  `ask`). `approval.rs` words the question and reads the answer;
  `alwaysbot-brain/src/approvals.rs` talks to the runtime API; the desktop
  engine polls it while a reply is on its way, and so do the terminal face
  and `alwaysbot chat` (`alwaysbot-cli/src/ask.rs`, `Asker`; the rules
  themselves are `approval::first_step` and `approval::keep`). Never speak model-chosen text
  in the question, and never let a tool reach the runtime's own ports.
- First start (`alwaysbot-brain/src/discover.rs`, desktop `setup.rs` and
  `ui/setup.*`, CLI `setup.rs`): with no configuration file the desktop
  opens the welcome window and `init` looks for models. Discovery asks only
  127.0.0.1, on the known servers' ports, with no proxy; downloads go only
  through a loopback Ollama and only for the models in `DOWNLOADS`. A coding
  agent is offered when installed but never picked for the user, since it
  is not local. The window offers three kinds of brain side by side (this
  computer, an API key, a coding agent) so it never dead-ends when Ollama
  is missing; it looks again every few seconds while Ollama is missing or
  stopped. Cloud services are `alwaysbot-core/src/keys.rs`
  (`CLOUD_PROVIDERS`), keys live in `keys.env` (0600) and `keys::lookup`
  reads the environment first. Every cloud choice, there and in the
  settings, shows the privacy and cost notes from `keys.rs`. `BrainConfig`'s default is `direct`; a file that names no
  brain still means Symbiont (`names_brain`), so older files keep working.
- Local and cloud boundary: `alwaysbot-core/src/reach.rs` sorts an address
  into this computer, my server or cloud without any lookup (unknown counts
  as cloud); `BrainConfig::reach` applies a table's `reach` override, and
  coding agents are cloud. `take_turn` builds every request twice: the full
  one and `BrainRequest::question_only` (persona, clock and the question;
  no facts, summaries, notes, history or location). `FallbackBrain` sends a
  fallback that leaves home (`BrainConfig::fallback_leaves_home`) only what
  `brain.cloud_fallback` allows, and a request without a plain version
  (session summaries) never. Brains report who answered through
  `Brain::answer`; front ends show `Origin::label`. Anything new that sends
  user context somewhere must go through the same check, and its tests must
  say what is and is not sent.
- The user's own server and personal agents (`alwaysbot-core/src/endpoints.rs`)
  are the `direct` brain answering elsewhere (`BrainConfig::direct_target`:
  `[brain.agent]`, then `[brain.server]`, then `[brain.direct]`), not brain
  kinds. A server (`alwaysbot server use`, `alwaysbot-brain/src/myserver.rs`)
  gets the full request; when it cannot be reached the `[brain.direct]`
  model on this computer stands in through `FallbackBrain::with_aside`
  ("Home GPU unavailable"). An agent (OpenClaw, Hermes Agent;
  `own_agent.rs`) counts as the cloud on any address and gets the
  question-only prompt plus the conversation, never facts, journal or notes
  unless `send_memory`; its answers carry "its own permissions" in
  `Origin::asides`. Keys are only ever named (`api_key_env`), read from the
  environment or the Symbiont project's `.env`.
- Local MCP servers (`alwaysbot-brain/src/mcp.rs`, `bridge.json`): a
  server that needs a key names it, never holds it: `--env NAME=FROM` for a
  started server, `${NAME}` in its arguments or in a `--header` for a
  listening one. `Server::resolve` fills keys in per session from the
  environment, `keys.env` (`alwaysbot mcp key`) or the Symbiont `.env`, and
  `withhold` takes the values out of descriptions, answers and errors.
- Calls from coding agents (`docs/agent-calls.md`): `alwaysbot mcp serve`
  (`alwaysbot-cli/src/mcp_serve.rs`) is an MCP server on stdin and stdout
  for both the handshake versions and 2026-07-28, with four tools. It
  hands each call to the desktop app over `calls.sock`
  (`control_channel::call`, one call per connection; closing it takes the
  call back). The app's `Desk` (`alwaysbot-desktop/src/agent_calls.rs`)
  decides when the engine shows it. Keep these: off by default
  (`[agent_calls]`); the permissions preset applies with every brain; only
  the question's own buttons, its "Type an answer" box or speech right
  after it was read out answer an agent; what agents write is shown as
  text, named after its agent, and never reaches the conversation, memory
  or the activity log. `ALWAYSBOT_ASKS` in the environment of the bot's
  own brain keeps that one out.
- Do not copy code from other projects without checking the license.

## Git

- `main` is the default branch. Work on short, neutrally named branches such
  as `feat/<topic>` or `fix/<topic>` and open a pull request.
- Commit messages: an imperative subject line, then what and why.
- No AI-tool attribution anywhere: no co-author trailers, generated-by lines,
  tool or vendor names in commit messages, committed files or branch names.
  Naming a tool is fine only where it is a product feature (for example a
  supported brain).
- The repository is public. Keep personal details, tokens, private paths and
  email addresses out of commits, issues and pull requests.

## Desktop window notes

- The face window's size is always pinned: its smallest and largest size
  are both set to the size wanted (`fix_size` in the desktop crate). A GTK
  window marked not resizable ignores later size changes and takes its
  content's natural size, which made the window far too large on Wayland.
  The user resizes it from the page (`ui/resize.js`, a corner handle and
  Ctrl+wheel), never through the desktop's own resizing: with the chat
  closed the face scales by zooming the page (`set_zoom`, so it is drawn
  afresh and stays sharp; the layout stays 240 by 250 page units), with the
  chat open the window takes any size. `face_size.rs` holds the sizes,
  bounds and the `face-size` file; `FaceWindow` in main.rs applies them.
- `set_click_areas` sets the GTK input shape from the page's visible parts,
  so the see-through area lets clicks through. The page measures in its
  own units; Rust multiplies by the zoom and sets the shape again whenever
  the zoom changes, and while the size is dragged the whole window takes
  the pointer.
- `theme.rs` reads light or dark from `org.gnome.desktop.interface` through
  GIO, follows changes, and the pages get it through `ui/theme.js`
  (`data-theme` on the root; light styles at the end of each style sheet).
  `bot.theme` can pin light or dark. The accent (`bot.accent`: a preset or
  `character`, the pack's `accent` named color) becomes tints in
  `alwaysbot-core/src/look.rs`, which tests that text on them keeps 4.5:1
  in both themes for every preset and any pack color; `theme.js` sets them
  as `--accent`, `--on-accent`, `--you` and `--glow` (the eyes' rest
  color). Style sheets use those variables, never a fixed accent. The
  amber "left this computer" label is never tinted.
- `control.rs` is a Unix socket in AlwaysBot's folder (a named pipe made
  from the same path on Windows, `alwaysbot-core/src/control_channel.rs`):
  `alwaysbot-desktop --talk` and friends reach the running face, and a
  second start shows the first. Only one AlwaysBot runs at a time: the desktop app (before any
  window), `alwaysbot face` and `alwaysbot listen` take an advisory lock on
  `running.lock` (`alwaysbot-core/src/instance.rs`), which the system drops
  when the process ends, crash or not. The socket's own "still answers"
  check stays for AlwaysBots older than the lock. One-off commands such as
  `chat` take no lock. On Wayland the app does not register the global hotkey (it would
  never fire) and says so in the chat and the settings.
- Symbiont with the app (`alwaysbot-desktop/src/symbiont_run.rs`): while
  Symbiont is the brain, the engine's outer loop starts `alwaysbot
  symbiont up` as a child (output in `symbiont.log`) unless its ports are
  taken, and stops it on quit or when another brain is picked. It never
  runs `symbiont init`; a missing project or `symbi` becomes a chat note.
- Start at login (`alwaysbot-core/src/autostart.rs`): an opt-in XDG
  autostart entry written and removed by the settings switch and
  `alwaysbot autostart on|off|status`. It starts `$APPIMAGE` when set, the
  bare program name when that is what `PATH` finds, else the full path; a
  mark line keeps hand-made entries from being replaced or removed.
  Hyprland and Sway ignore these entries (`exec-once`, documented).
- Audio device probing runs with the process's error output switched off
  (`quietly` in `devices.rs`); `ALWAYSBOT_AUDIO_DEBUG=1` turns that off.
- Tested on X11 under a virtual display only. Wayland behavior comes from
  user reports.
- The pet is the default and the face in its window the "simple window":
  build new things for the pet first. `Paths::is_new_install` (no birthday,
  no memory, no `desktop-mode` file) decides a first start, `pet::first_look`
  what to show; anyone who ran an earlier version keeps the window. A pet
  the desktop refuses goes through `pet_refused` in `main.rs`, which the
  welcome window and the face's chat fetch.
- Pet mode: how the pet moves is `alwaysbot-core/src/roam.rs`
  (pure, tested); `pet.rs` steps it 20 times a second on its own thread and
  moves a small window with it (a window the size of the screen cost several
  times the CPU when drawn without a GPU). On Wayland that window is a
  layer-shell surface placed by its margins; on X11 an ordinary window that
  is moved. `desk.rs` reads window positions from Hyprland's socket, Sway's
  IPC or X11 properties. Our own ordinary windows (Info Sheet, settings,
  welcome, activity; `SOLID_TITLES` in `desk.rs`, matched by title) count
  like anyone's, so they hide the window tops beneath them; the pet's own
  window and the face are always left out. Clicks pass through everything but the pet and its
  chat (input shape, as for the face). A headless Sway (`WLR_BACKENDS=headless
  sway` plus `grim`) shows the pet and its walking on windows; pointer input
  does not reach WebKit there, so clicking and dragging are untested.
  The pet's speech bubble stays until the reply is complete and the voice
  has stopped (the face's `talking`, which with a voice is true exactly
  while it plays), then lingers briefly; a reply that was only shown stays
  for a reading time by length (`pet.js`, `fadeBubble`).
- The canvas (`docs/canvas.md`): everything it decides is in
  `alwaysbot-core/src/canvas/` (pure, tested): `surface.rs` the closed
  format, `compose.rs` Markdown to parts, `ask.rs` what the user's words
  mean, `look.rs` looks and trying them, `layout.rs` places, `board.rs` the
  sheets and their file, `facts.rs` sheets about this computer,
  `arrange.rs` and `named.rs` changes in the user's own words ("make the
  timer card bigger"), `means.rs` what Enter would do, said before it is
  pressed, `glance.rs` a card's small form, `since.rs` what changed since
  the user last looked (`canvas-seen.json`, fingerprints only for anything
  private). Typed on the canvas, in the chat or spoken, words are read by
  the same code; what the canvas does not do goes to the bot at once. The
  desktop's `canvas.rs` holds the window and `ui/canvas*.js` only draws. A
  new kind of part needs its `Slot` in `surface.rs`, a builder in
  `canvas-parts.js`, and its way back to Markdown in `compose.rs`.
  Live sheets from outside: `feeds.rs` in core decides what an answer looks
  like, `alwaysbot-brain/src/feeds.rs` fetches it (no model; MCP tools only
  when enabled, read-only and not refused), the desktop keeps the timer.
  `logs.rs` turns the journal, log files and records into events;
  `agents.rs` lists Claude Code's sessions (`claude agents --json`) and
  Symbiont's agents (runtime API), and Codex and Antigravity sessions from
  their hooks (`agent_hooks.rs`, `alwaysbot agents watch`; the hook must
  print nothing that decides anything and always succeed), watched only. Tool answers, logs and
  agents never go to a brain, and contents are never saved.
  `Topic::may_be_asked_about` keeps calendar, reminders, watches and the
  activity log away from brains: a new topic must decide it. The window
  has no bot of its own: the pet or the face says the replies, and the page
  shows one only while both are hidden. It is sized like the Info Sheet
  (`crate::fix_size`), so tiling desktops float it.
- Signature moves: a pack's optional `moves.toml` holds its moves and
  traits (`alwaysbot-core/src/moves.rs`; kept out of `character.toml`, which
  stays format 1, so released versions that read only the manifest and its
  pictures still load the pack): poses of checked numbers that
  `ui/character.js` plays with the Web Animations API on the separate
  `translate`/`rotate`/`scale` properties, so role animations and a part's
  own transform stay untouched. Roaming (`roam.rs`) starts them on request
  (`Input::Move`, from `ReplyEvent::Move`, which is `[trick: name]` for any
  name that is not a built-in trick), on a mood change and as idle
  show-offs; `PetView.signature`/`take` tell the page. `/move` is answered
  in `take_turn` from `BotConfig::moves`, a runtime-only list the desktop
  engine fills from the chosen pack.
- State looks: a pack's optional `states.toml`
  (`alwaysbot-core/src/states.rs`, a separate file for the same reason as
  `moves.toml`) gives listening, speaking and working a looping pose,
  swapped named colors and an eye color, and `[float]` makes the body
  hover in a `.float` wrapper with `ground` parts left outside it.
  `ui/character.js` (`stateFor`, `showState`) plays them on the same
  translate/rotate/scale properties as moves; the state comes from the
  face's mood (listening, thinking) and `talking`. Every built-in and
  store character must have all three looks (`StatesFile::missing`; the
  built-in test and the store's index refuse packs without them); a user's
  own pack still loads without. Besides, `placeCues` in `ui/character.js`
  draws AlwaysBot's own signs for every pack (sound arcs while listening,
  dots while working; `pet.css` shows them by mood). `placeEggs` adds the
  props for the pet's surprises the same way (dizzy stars, the smudge of
  a knock on the glass, sweat drops, flushed cheeks, a fan and a cloth),
  shown by `act-*` and `strain-*` classes, so no pack needs anything for
  them. Those that sit on the face go inside the part that carries it,
  with `--face-*` measured in that part's box, so they move with the head
  in every act and move; only the glass smudge stays on the pet's box.
- Props and scenes: a pack's optional `props.toml`
  (`alwaysbot-core/src/props.rs`) holds pictures that come into the scene
  and short scenes with them, posed like moves (props may be named in
  `parts`). `idle` scenes join the repertoire as `Signature { props: true }`:
  roaming starts them by itself only on a free desktop and never as a
  dance, and the page plays them from `play` like a move. The `sleep`
  scene is the page's alone (`sleepScene` in `ui/character.js`, driven by
  `act-sleep`): in and held, a loop on top, then played backward on
  waking, while roaming holds the pet still for `Repertoire::wake_seconds`.
  Props are drawn in `.props` layers beside the rig, so a scene can move
  the body without them. The store sends `props.toml` and pictures only
  props use in `extras.json`, so released versions install the pack
  without them.
- Music and film looks: a pack's optional `media.toml`
  (`alwaysbot-core/src/media_looks.rs`), with props of its own. Roaming
  decides (`Pet::enjoying`: `PetView.media`, and `media_moves` for whether
  the loop plays now), `Presence::joining` does the same for the face
  window, and the page draws it (`enjoy` and `popcorn` in
  `ui/character.js`). Loops play in bouts with rests, to keep idle CPU low.
  Headphones stay the sign for "microphone off". The store sends the file
  and pictures only it uses as `media_files` in `extras.json`.
- Habits: a pack's optional `habits.toml` (`alwaysbot-core/src/habits.rs`):
  `open_eyes`, and what it wears for big stunts. Roaming holds a stunt back
  for `Repertoire::kit_seconds` (`Pet::kitting_up`, shown as standing) and
  says so in `PetView.kitted` until the pet is on its feet again; the page
  puts the things on and off (`wearKit` in `ui/character.js`). The store
  sends the file and pictures only it uses as `habit_files` in `extras.json`.
- Endless CSS animations keep a window drawing 60 times a second, so
  nothing at rest may have one: blinks, breaths, ear and tail twitches are
  single beats started by `live` in `ui/character.js`.
- Big stunts (`alwaysbot-core/src/roam/big.rs`): hopping up windows that form steps to plant a flag, the cannon,
  the zip line, the balloon ride (ending under the parachute), the helicopter
  backpack (crashing into the top of the screen, or into a side, which
  hands over to the throw's splat and slide), the binary
  shower and hair dryer at a side of the screen, and a rare
  visit from another of the user's characters (`Pet::set_guests`, sent by
  `pet.rs` from `character::available`). Each describes its props as
  `PropView`s, which `ui/pet.js` (`drawProps`) draws in one SVG layer for
  every pack, and says how much room it needs so the window holds still
  over it. The visitor is built by `character.js` like the pet; `pet.css`
  styles both through `:is(#pet, #visitor)`. The backpack, while worn, has
  its own element (`#gadget`) that glides with the pet and is drawn once,
  only its rotor changing in flight, over a stage of at most
  `COPTER_STAGE`, and `raisedHands`
  works out from the pack where its handles go. The shower has its own
  element in front of the pet (`#shower`): the head and the dryer are
  drawn once and slid, and the digits are copied onto a canvas about 30
  times a second, over a stage only a few pets wide. Nothing here may be tied to
  switching desktops: a desktop switch is always instant.
  Started by the pet itself, these, the rope swing, laps and visits wait
  for a free desktop (`Pet::set_desktop`): `alwaysbot-desktop/src/idle.rs`
  says whether the user has been away from keyboard and mouse for
  `IDLE_AFTER` (Wayland ext-idle-notify, X11 screen saver extension; never
  keys or pointer positions), and `FaceView.media_playing` says whether
  anything plays regardless of the pet's music and video settings.
- The grappling hook (`alwaysbot-core/src/roam/hook.rs`): the way up to a
  window whose bottom edge is over `REACH` pet heights above the pet. It is
  getting about, not a big stunt: no free desktop needed, not under
  `pet_stunts`, and resting on its own (`Pet::hook_rest`). It shares the
  stunts' walk to the start (`Big::Hook`) and the rope swing's looks (acts
  `shoot` and `reel`, `RopeView` with `grapple` set), so every pack can do
  it, and ends in the ordinary climb up the window's side.
- Sweating under load: `alwaysbot-core/src/strain.rs` turns totals from
  `/proc/stat` and `/proc/meminfo` into a `Strain` with a 30 s delay and a
  band either side (`LoadWatch`); `pet.rs` reads the two files every 5 s
  while `bot.pet_sweat` is on and calls `Pet::set_strain`. Only totals,
  never process names; nothing is stored or sent. Shaking while carried is
  `roam::Shake`, fed the carried pointer's places in `pet.rs`.
- Touch commands (`alwaysbot-core/src/touch.rs`, `bot.pet_gestures`): the
  page only reports hover places (`pet_hover`) and click lengths
  (`pet_poke`); `pet.rs` (`Roaming`) recognizes strokes, pokes, flicks
  (`touch::flick`, far faster than an ordinary throw, which keeps its
  splat) and corner tucks (`touch::tuck`), and turns a shake into
  `Command::Cancel` while the bot is busy (dizzy otherwise). Putting the pet
  away (`roam::Parked`, `Pet::flick`/`tuck`) sends `Command::Dnd(true)`,
  and pulling it out `Dnd(false)` unless do-not-disturb was already on; a
  poke is `Command::Poke` (newest envelope, else nothing: the chat it opens shows the state).
  Pointer input is untested on Wayland.
- Characters: the pet's body comes from a character pack
  (`alwaysbot-core/src/character.rs` reads and checks it; `ui/character.js`
  builds it from plain data). Parts are boxes with a role class, and
  `pet.css` animates by role, so new moves go there and work for every pack.
  Packs stay data only: fixed manifest fields, colors and radii checked
  before they reach a style, pictures as data: images (the page's CSP allows
  `img-src data:`), SVG checked for scripts and outside links, size limits.
  Moods show on the body too (`pet.css`, "Standing still, the body shows
  the mood"), by role, for every pack; ears (`ear`, inside the head) and
  tails have their own moves. The pet's size comes from its pack (`roam::Size`). A new built-in pack is
  a folder in `characters/`; its test checks every one. Look at a change
  with `alwaysbot character preview <folder>` in a browser
  (`?act=walk&theme=light&at=250` gives a still; `embed=1` shows only the
  pet, as the store's gallery does).
- Character store: community packs live in the separate repository
  jaschadub/alwaysbot-characters (`packs/<id>/`, a workflow-built and
  cosign-signed `index.json`, the gallery in `site/`). `alwaysbot-core/src/store.rs`
  reads and checks the index, builds it (`alwaysbot character index`, used
  by that repository's workflow), and installs: every file must match the
  index's size and SHA-256, then pass `Pack::parse`, and is written through
  a dot-folder that `character::available` skips. A user's own pack with
  the same name is never replaced; `remove` touches only packs recorded in
  `characters/.store.json`. Downloads (`alwaysbot-brain/src/store.rs`) come
  only from `STORE_BASE` over HTTPS (or `ALWAYSBOT_CHARACTER_STORE`, HTTPS or
  loopback HTTP, for testing), follow no redirects and have size limits set
  before they start. Nothing goes online or updates unless the user asks
  (`character browse|add|remove`, the settings window's store list,
  `alwaysbot-desktop/src/store.rs`).
- The published `index.json` must stay readable by released AlwaysBots,
  which refuse any field they do not know (0.4.0-beta.2 and older). New
  per-pack facts (the `added` day so far) go in `extras.json`, which the
  app reads if it can and otherwise goes without; never add a field to
  `index.json` entries. A pack this AlwaysBot cannot read is left out of
  the list (`Index::skipped`), never the whole store.

## Per-OS parts

Linux is the only supported system, but a Mac port is under way on its own
branch. Code that only works on Linux sits behind a small function compiled
with `#[cfg(target_os = "linux")]`, next to a `#[cfg(not(target_os =
"linux"))]` twin that answers "not available on this system yet" (or
`None`, or nothing to do). The logic around them (intent matching,
parsing, prompts, version comparison, the activity log) stays
platform-neutral and tested on every system. File modes (0600, 0700) use
`#[cfg(unix)]`, which covers a Mac too. Keep new features to this shape:
the system-specific part as small as it can be, in one place.

| Feature | Linux part | What a Mac counterpart needs |
|---|---|---|
| Clipboard help | `read_text` in `alwaysbot-desktop/src/clipboard.rs`: `wl-paste`, else `xclip` | The general pasteboard's text (NSPasteboard, through `pbpaste` with fixed arguments or the `arboard` crate). `alwaysbot_core::clipboard::holds` reads type names; map `public.utf8-plain-text` and `public.png` to it. |
| Screenshot questions | `take_region` and `private_folder` in `alwaysbot-desktop/src/screen.rs`: `slurp` + `grim`, `gnome-screenshot -a`, `maim -s`, a 0700 folder under `XDG_RUNTIME_DIR` owned by the uid of `/proc/self` | `screencapture -i -x -t png <file>` (Esc leaves no file, which already reads as canceled), the Screen Recording permission (asked by the system on first use), a 0700 folder under the per-user `$TMPDIR`. Tesseract from Homebrew. The install hints in `alwaysbot_core::screenshot` (`pick_taker`, `route`) name apt and need brew wording there. |
| Notification awareness | `watch` in `alwaysbot-desktop/src/notices.rs`: `dbus-monitor` on the session bus | No public API lets an app observe other apps' notifications (UNUserNotificationCenter covers only its own; the Notification Center database is private and needs Full Disk Access). Expect this to stay unavailable on a Mac: hide or explain the switch. Reading out and questions are shared code and would work with any source. |
| Pet monitor and workspace | `event_socket` and `listen` in `alwaysbot-desktop/src/outputs.rs`, `hyprland_outputs` in `desk.rs`, `move_to_output` in `pet.rs`, `set_monitor` in `alwaysbot-layer` (Hyprland IPC, gtk-layer-shell) | Displays from Core Graphics or NSScreen (`CGGetActiveDisplayList`, `CGDisplayBounds`, `NSScreen.localizedName`) turned into `outputs::Output`, and moving the window by setting its frame on that screen. Spaces have no public API, so there is no "which workspace is shown": `follow` maps to `NSWindowCollectionBehaviorCanJoinAllSpaces`, `stay` to leaving it off (the window keeps to the Space it opened on). |
| Update notices | `detect_install` in `alwaysbot-brain/src/update.rs` (`$APPIMAGE`, `dpkg -S`, `rpm -qf`); `choose_asset` and `install_command` in `alwaysbot-core/src/update.rs` know .deb, .rpm and AppImage | Elsewhere `detect_install` says `Install::Other`, so only the release page is shown and no command. A Mac needs a `.dmg` asset per architecture from the release workflow, signed with cosign and listed in `SHA256SUMS`, an `Install` variant for an app bundle, and its command text (open the image, drag the app to Applications). `fetch::COSIGN_HINT` names apt; `brew install cosign` there. |
| `doctor --fix` | `layer_shell_missing` in `alwaysbot-cli/src/doctor_fix.rs` (libgtk-layer-shell, apt hint) | Homebrew hints (`brew install ollama`, `cosign`, `tesseract`). Microphone, Screen Recording and Accessibility permissions are granted in System Settings and belong under "Still up to you", never fixed by the program. |
| Follow-up listening, voice preview, second language | none: they go through the audio engine and the settings window | Nothing beyond the audio engine itself. |
| Activity log, backup, "what I know" | none | Nothing; the log file is 0600 through `cfg(unix)`. |
| Fact lookup, conversation search, memory tidy-up | none: SQLite and the engine's idle clock | Nothing. The desktop engine's idle hook uses the same touch clock on every system. |

## Packaging and releases

- `.github/workflows/release.yml` builds the Linux packages on a `v*` tag
  (or by hand): a .deb, an .rpm and an AppImage through the Tauri bundler,
  plus a tarball of both programs, and an Arch Linux package built in the
  `archlinux` container with `packaging/arch/build-package.sh` (makepkg as a
  non-root user, version taken from `Cargo.toml`; the PKGBUILD's own
  version line is only for building by hand). Arch is rolling, so a failed
  Arch build leaves that package out instead of holding the release, and
  `.github/workflows/arch.yml` builds and tests on Arch apart from the main
  CI check (on pushes and weekly). The PKGBUILD builds with plain cargo and
  `--features tauri/custom-protocol`, so its file list (programs, desktop
  entry, icons, license) is kept by hand in `package()`. The tag must match the workspace version
  in `Cargo.toml`. A second job, which runs no project code, signs every file
  with keyless cosign (`<file>.sigstore.json`), verifies the signatures and
  attaches everything to a draft release, which a maintainer publishes.
- The bundle settings are in `crates/alwaysbot-desktop/tauri.conf.json`.
  `beforeBuildCommand` builds the `alwaysbot` command line program first, and
  the .deb and .rpm carry it as `/usr/bin/alwaysbot`. Runtime libraries that
  the bundler cannot see go under `bundle.linux.deb` and `rpm`; pet mode's
  gtk-layer-shell is only recommended, since it is loaded at run time.
- whisper.cpp tunes itself to the build machine by default. Release builds
  set `CMAKE_PROJECT_INCLUDE_BEFORE` to `packaging/portable-cpu.cmake`, which
  turns that off (AVX2 baseline). Keep it for any build that is handed out.
- `install.sh` at the top of the repository is the one-line installer
  served at alwaysbot.org/install.sh (a copy in the jaschadub/alwaysbot.org
  repository; copy it there again after every change). It builds the
  release file names itself, so a change to the names in `release.yml`
  needs the same change there. Keep it bash 3.2 compatible (macOS),
  shellcheck clean (CI runs it and a `--dry-run`), with every change to the
  system going through `run` or `as_root` so `--dry-run` stays honest.
- Try a package build locally: `npm ci --ignore-scripts --prefix
  packaging/tauri-cli`, then from `crates/alwaysbot-desktop`
  `../../packaging/tauri-cli/node_modules/.bin/tauri build --ci -- --locked`
  (also needs `patchelf`, `libfuse2` and `rpm`); files land in
  `target/release/bundle/`.
- A new Tauri command goes in `generate_handler!`, in the same place in
  `crates/alwaysbot-desktop/commands.txt`, and as `allow-<name>` in the
  `capabilities/` file of each window whose page calls it. A test compares
  the three.
- Workflows name every action by its full commit, with the version in a
  comment, and the packaging tool comes from `packaging/tauri-cli`'s
  lock file. To update one, change the commit or run `npm install` there.

## Status and roadmap

Built: text chat, brains, memory with note vaults, do-not-disturb, personas,
easter eggs, the Symbiont scaffold, the terminal face with its chat panel and
voice, the desktop window with chat, tray, voice and settings, Kokoro through
a local speech server next to Piper, interrupting by wake word, button,
hotkey and by talking over the bot with echo canceling, signed Linux
packages, the clock in every prompt, weather and user-added web APIs as
narrowly scoped Symbiont tools, permissions presets with "ask first"
approval (desktop face, terminal face, `alwaysbot chat` and `alwaysbot approvals`), tools that change things
behind that approval, the voice loop itself (all voice is little tested
on real hardware), pet mode with its characters, stunts and the character
store, reminders and timers, notes commands, the notes search index, web
search, the page reader and the opt-in browser, the local MCP bridge, your own server and
personal agent brains, the morning brief, watches, Home Assistant, the activity log, "What I know
about you", backup and restore, clipboard, screen and notification help,
the update check and `doctor --fix`.

Next: see `docs/roadmap.md` (doing things in the browser, coding agents as Symbiont managed agents, code signing). macOS
support (Apple silicon, unsigned) is in main: Mac-only code
sits behind `cfg(target_os = "macos")`, native calls live in
`alwaysbot-layer/src/macos.rs` and `alwaysbot-desktop/src/native/`, and the
`macOS` workflow checks it on every push (see `docs/macos.md`). Windows
support (new, Windows 11 x64, an installer without a Windows certificate in
releases) is in main too (`docs/windows.md`, the `Windows` workflow on every
push): Windows-only code sits behind `cfg(windows)`;
click-through shares the Mac's pointer watcher (`native/watched.rs`);
programs are looked up with `alwaysbot_core::program`, which tries the
`PATHEXT` endings there, so never test for a program with a bare
`dir.join(name).is_file()`.
