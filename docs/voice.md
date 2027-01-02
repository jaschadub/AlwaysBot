# Voice

Say "hey" and your bot's name, and it looks up, listens and answers out
loud. After each answer it keeps listening for a few seconds, so you can
reply without the wake word, and you can talk over it at any time.

All of the voice runs on your computer:
[rustpotter-ng](https://github.com/jaschadub/rustpotter-ng) for the wake word,
[whisper.cpp](https://github.com/ggerganov/whisper.cpp) for speech
recognition, WebRTC's echo canceler, and
[Kokoro](https://huggingface.co/hexgrad/Kokoro-82M) or
[Piper](https://github.com/rhasspy/piper) for the bot's voice. Only the
text of what you said goes on, to the brain you chose
([Running fully local](local.md)).

## Setting up

Voice comes in steps, and each works without the ones after it:

| Step | Gives you | Needs |
|---|---|---|
| 1. Ears | Push-to-talk, written answers | A Whisper model |
| 2. A voice | Spoken answers | Kokoro or Piper (until then, the system voice) |
| 3. A wake word | Hands-free | A recording of you saying "hey <name>" |

**The easy way:** in the desktop app, open Settings, **Voice**:

- **Download speech recognition** fetches the Whisper model.
- **Download a voice** fetches a Piper voice and, on Linux and Windows,
  the Piper program with it if you have none (kept in AlwaysBot's own
  folder). On a Mac, install `piper` first; Settings shows the command.
- **Teach it "hey <name>"** records you five times and picks how strict
  to be from those recordings.
- **Try the wake word** (once one is taught) records you saying it once and
  shows its score next to the strictness: at or over it wakes the bot.
  "Nothing heard" points at the microphone, a low score at the wake word,
  which teaching it again usually fixes.

Each takes effect at once. `alwaysbot doctor` and the Voice tab show what
works and what is missing. Until the wake word is taught, saying the bot's
name does nothing: the microphone opens only when you press the talk
button. The desktop app says so once, in its bubble, and the talk button's
tooltip keeps saying so.

The wake word is a recording of the name, so renaming the bot needs it
taught again. Until then the old "hey <name>" keeps waking the bot. The
Voice tab offers to teach the new one, and `alwaysbot doctor` and a one-time
bubble also say which phrase is still saved.

**By hand:**

1. Ears (about 150 MB; on a Mac the folder is
   `~/Library/Application Support/alwaysbot/models`):
   ```sh
   mkdir -p ~/.config/alwaysbot/models && cd ~/.config/alwaysbot/models
   curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin
   alwaysbot mic-test      # a level bar, then what it understood
   ```
2. A voice: start a [Kokoro speech server](#which-voice), or install Piper
   and a voice:
   ```sh
   pipx install piper-tts         # Ubuntu/Debian: sudo apt install pipx first; Mac: brew install pipx, or without Homebrew: python3 -m pip install --user pipx && python3 -m pipx install piper-tts
   cd ~/.config/alwaysbot/models
   curl -L -o voice.onnx https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx
   curl -L -o voice.onnx.json https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx.json
   ```
   Do not install Ubuntu's `piper` package: it is a different program (a
   gaming mouse tool). If your `piper` lives elsewhere, set `voice.piper`.
3. A wake word:
   ```sh
   alwaysbot wake train
   ```
   It records you five times, then sets `wake_threshold` from how alike
   the takes are. The takes are kept in `wake.takes/` beside `wake.rpw`.
   When a newer AlwaysBot brings better wake word features, it rebuilds
   your wake word from them on start, sets a new `wake_threshold`, and
   says so once. A wake word taught before AlwaysBot kept the takes keeps
   working as it is; teach it again to get the better features.

Then press the microphone button on the face, Ctrl+L in the terminal face,
or a key bound to `alwaysbot-desktop --talk` (the way to go on
[Wayland](wayland.md)). Without a face, `alwaysbot listen` does the same.

With neither Kokoro nor Piper, the bot speaks with the system voice: the
macOS voice on a Mac, `espeak-ng` on Linux if installed (`sudo apt install
espeak-ng`). Set `system_voice = false` under `[voice]` to stay silent
instead.

Spoken answers are kept short, usually one sentence. Links and sources are
never read out; they stay in the chat.

## Answering back without the wake word

After an answer said out loud, the bot listens for 8 more seconds, so you
can just reply. When you stay quiet it goes back to waiting for its name.

There is no such window when the answer was not spoken (typed question,
muted, on a call, do-not-disturb, [text-only chat](#text-only-chat)),
while the microphone picks up music or a video (the singing or the dialogue
would be taken for you; with headphones on the window opens as usual), or
after you stopped it.

Set the length with "Listen for an answer" in Settings
(`follow_up_seconds` under `[voice]`; 0 turns it off).

### Talk that isn't for the bot

The window hears whatever is said in the room, so the bot checks that what
it heard there (or heard when someone talked over it, or after a wake word
whose name check took too long to confirm) was said to it before
answering ("Only answer what is said to it" in Settings,
`check_follow_up` under `[voice]`, on by default). Talk that isn't for it
is dropped silently and the bot goes back to waiting for its name.

- **Dropped at once:** only the start of a sentence ("And...", "So,
  um"), and a start that nobody finishes. Said with the wake word, an
  unfinished start is still answered as it is.
- **Decided at once:** its name at the start or end ("Nova, and
  Saturday?"), a word for it ("stop", "thanks", "say that again"), or a
  plain yes or no when it just asked you something. Any other short line
  goes to the model.
- **Decided by a model:** everything else goes to a local model: with
  Symbiont as the brain, the model Symbiont answers with (already loaded),
  else the one in `[brain.direct]` (`gemma4:e4b` by default). It gets only
  the bot's answer from the last ten minutes, if any, and the heard line, and only when that model runs on this computer
  or your own server. Whatever brain answers you, overheard talk never
  goes to the cloud to find out. With `gemma4:e4b` on four CPU cores and
  no GPU this adds about 2 seconds to such a follow-up; a GPU answers in a
  fraction of that. The model is loaded while the bot answers your first
  question, so the check does not wait for it.
- **Without such a model**, or when it takes over 3 seconds, simple rules
  decide, and they only let through a line that asks the bot for
  something ("can you…", "what about…"). `alwaysbot doctor` says which
  model does the check, or that only the rules do.

#### Trying the small built-in check (Laya)

There is a second way to check, off by default and not in the released
builds yet: a small model tuned for just this question, which runs inside
AlwaysBot. It needs no Ollama and no graphics card. It is a version of
[Laya](https://github.com/NandhaKishorM/laya) tuned on lines said to a
desktop bot and lines said to other people.

1. Build with it: `cargo run --release --locked -p alwaysbot-desktop
   --features laya` (the same feature works for `-p alwaysbot`).
2. Put the model's folder (`model.onnx`, `tokenizer.json` and
   `question.json`, 360 MB together) somewhere and name it in
   `config.toml`:
   ```toml
   [voice]
   overheard_model = "~/models/overheard"
   ```
3. `alwaysbot doctor`, built the same way, says "checked by Laya".

When its files are missing, the local model decides as before. It takes
about 1.1 GB of memory once the bot has heard you.

On four CPU cores without a GPU, lines right (each set has been split
between lines for the bot and lines for someone else):

| Lines | `gemma4:e4b` | Laya, tuned |
|---|---|---|
| 240 written for AlwaysBot | 215 | 211 |
| 100 real voice commands and dialogue lines | 66 | 87 |
| Time for one check | 2.3 s | 0.1 s |

`gemma4:e4b` mostly missed new requests that had nothing to do with its last
answer ("Call taxi"). Laya still misses some short follow-ups ("Who was king
then?"). Measure your own lines with the `addressed_bench` example in
`crates/alwaysbot-brain`.

Sounds that speech recognition writes down instead of words ("*sigh*",
"*mumbles*", "[BLANK_AUDIO]", "(laughs)") are taken out of what it heard,
and a line of only sounds is dropped. It never reaches a brain.

So that a conversation or a call next to it cannot keep it talking, the
bot answers at most two lines in a row heard without its name; the next
needs the wake word. Once it has dropped a line as not meant for it,
only its name starts listening for the next 5 minutes. It cannot tell
that you are on a phone that is not part of the computer, so mute it
or turn on do-not-disturb for such calls.

Tell it "I wasn't talking to you" and it says sorry in a word, asks no
brain, and listens only for its name for the next 15 minutes.

The wake word always works, so when the bot drops something you meant
for it, say its name. `ALWAYSBOT_VOICE_DEBUG=1` prints each check and why.

## Talking over the bot

You never have to wait for it to finish. Any of these stops it and makes
it listen, also while it is still thinking:

- start talking (`voice.talk_over`, on by default)
- say the wake phrase
- the microphone button, or Ctrl+L in the terminal face
- the hotkey Ctrl+Alt+Space (`voice.hotkey`; X11 only)
- `alwaysbot-desktop --talk`, bound to a key (works on Wayland)

Esc or the stop button just makes it quiet.

### Echo canceling

Talking over works on laptop speakers because AlwaysBot removes its own
voice from what the microphone hears. With a headset, or if your desktop
already cancels echo, turn off `voice.echo_cancel`.

If it stops by itself or ignores you, run `alwaysbot echo-test`: it
measures your room and suggests a `voice.talk_over_level` (raise it if the
bot stops by itself, lower it if it ignores you).
`ALWAYSBOT_VOICE_DEBUG=1` prints live levels.

To cancel echo for the whole desktop instead (it helps calls in other
programs too), load PipeWire's module and set `echo_cancel = false`:

```sh
pactl load-module module-echo-cancel aec_method=webrtc \
  source_name=echo_cancel_source sink_name=echo_cancel_sink
pactl set-default-source echo_cancel_source
pactl set-default-sink echo_cancel_sink
```

## Which voice

| Voice | Sounds | Needs |
|---|---|---|
| Kokoro | Natural | A local speech server and a fair processor or any GPU |
| Piper | Clear but synthetic | Almost nothing |
| System voice | macOS fair, espeak-ng robotic | Nothing on a Mac; `espeak-ng` on Linux |

The bot uses Kokoro when a speech server answers, then Piper, then the
system voice (`voice.engine = "auto"`; set `"server"` or `"piper"` to pin
one). To run Kokoro, with Docker:

```sh
docker run -d --restart unless-stopped --name kokoro \
  -p 127.0.0.1:8880:8880 ghcr.io/remsky/kokoro-fastapi-cpu:latest   # or the -gpu image
```

The image is a few GB. `127.0.0.1:` keeps it reachable from this computer
only. If the speech server stops while the bot runs, the bot says so
once, shows its replies as text, and speaks again by itself once the server
answers (`docker start kokoro`; `alwaysbot doctor --fix` offers to start a
stopped Kokoro container). The defaults under `[voice.server]` match it; any server with an
OpenAI-style `/v1/audio/speech` endpoint works too. Pick a voice in
Settings ("Preview this voice" plays it first) or set `voice =
"am_michael"`.

## A second language

If you speak two languages, it answers in the one you used, in a voice for
that language:

1. Use a Whisper model that is not English-only (no `.en` in its name),
   such as `ggml-small-q5_1.bin`, and set `stt_model` to it.
2. Download a [Piper voice](https://huggingface.co/rhasspy/piper-voices/tree/main)
   for the second language (the `.onnx` and `.onnx.json` files) into the
   models folder. Piper is needed for this even if you use Kokoro.
3. Pick "Second language" and its voice in Settings, Voice, or:
   ```toml
   [voice]
   language = "en"
   second_language = "de"
   second_voice = "de_DE-thorsten-medium.onnx"
   stt_model = "/home/you/.config/alwaysbot/models/ggml-small-q5_1.bin"
   ```

Typed messages and the wake word stay as they are. The terminal face and
`alwaysbot listen` hear both languages but do not tell the brain which one
you used.

## Text-only chat

Text-only chat closes the microphone and turns off spoken answers, and
remembers that for the next start. Switch it with:

- `/text` in any chat
- **Text-only chat on/off** in the tray menu, or "Text only" on the Voice tab
- `alwaysbot text-only on|off`, or `alwaysbot-desktop --toggle-text-only` for
  a key bind
- `text_only = true` under `[voice]`

The microphone switch, by contrast, keeps voice loaded so it is back at
once, and do-not-disturb follows your quiet hours.

## On a call

While you are on a call, the desktop app mutes itself: no wake word,
nothing said out loud, typed questions answered in writing. About 15
seconds after the call ends it listens again.

A call is any other program recording from a microphone or using a camera
(Zoom, Meet, Teams, Discord, Slack, Signal, screen sharing). It looks only
at which programs hold the microphone or a camera, the same thing your
desktop's microphone indicator shows. It never hears the call.

| Setting under `[voice]` | Default | Meaning |
|---|---|---|
| `mute_during_calls` | `true` | "Mute while I'm on a call" |
| `call_end_seconds` | `15` | Wait after a call before listening again |
| `call_ignore` | `[]` | Programs that never count, such as `["obs", "audacity"]` |

`alwaysbot calls --watch` shows what it sees. Linux needs `pw-dump`
(package `pipewire-bin`) or `pactl`. Virtual machines (virt-manager, QEMU,
GNOME Boxes, VirtualBox, VMware) hold the microphone for the guest while
they run, so they never count. A call on your phone is not noticed; use
mute or do-not-disturb for that.

## Sleep and headsets

After the computer slept, the sound server restarted, or a headset was
plugged in or out, the bot opens the microphone again by itself within a few
seconds and speaks on the device your desktop now uses. It says once when
the microphone is gone and once when it is back. A microphone you picked by
name in Settings is the one it waits for.

## Music and video

The desktop app notices when music or a video plays:

- Over a video, answers to typed questions are only shown.
- From speakers, the wake word needs a slightly surer match, so lyrics and
  dialogue don't wake it, and it doesn't listen for an answer back without
  the wake word. It goes by whether the microphone picks up voices for a
  while, so with headphones on it hears you as usual. If it misses you over
  loud speakers, turn "Harder to wake" off.
- The [pet and the face](pet-mode.md#music-and-video) move to music and
  settle down for a video.
- The pet's chat shows what is playing, with previous, play/pause and next.
- Music pauses while you talk to the bot, then plays again.
- Say or type "next song", "skip this one", "previous song", "pause the
  music" or "resume the music" and the bot presses that button on your
  player itself, whichever brain you use. On Linux only for now.

It asks your media players whether they are playing (MPRIS, as your
desktop's media keys do), and guesses music or video from the player and
the site or file. Image viewers (some, such as Gwenview, act like a player
for their slideshows) and pictures never count, and a player it does not
know counts only when it names an artist or album or the length of what it
plays. A program that says nothing at all counts as a video while it plays
sound and its window is full screen; games, calls and music players do not,
nor does a browser, which says itself when it plays. A video player with an
audio file open counts as music. A player whose sound is muted does not
count unless it says it is playing, and neither does one that froze with its
sound left open.
Hyprland and Sway say whose window that is. On other desktops it goes by any
full-screen window, and only while the pet is out. If it gets a program
wrong, add it to `media_ignore`. Song titles and artists are shown in the now-playing line
only; they are not saved or sent to the brain unless you turn on "Tell the
brain what's playing". No sound is kept.

| Setting | Default | In Settings |
|---|---|---|
| `quiet_during_video` | `true` | "Don't talk over a video" |
| `stricter_wake_during_media` | `true` | "Harder to wake while music or a video plays" |
| `pause_music_on_wake` | `true` | "Pause the music while I talk to it" |
| `now_playing` | `true` | "Show the song under the pet's chat" |
| `share_now_playing` | `false` | "Tell the brain what's playing" |
| `media_ignore` | `[]` | Players that never count, such as `["firefox"]` |

`alwaysbot media --watch` shows what it sees.

## Microphone and speakers

The bot uses the system's default microphone and speakers. With PipeWire
or PulseAudio, choose them in your desktop's sound settings and leave
`input_device` and `output_device` unset. Without a sound server,
`alwaysbot devices` lists the sound cards and the line to use, such as
`input_device = "USB Webcam"`.

## Starting on the answer early

With a model on this computer or on your own server, the bot starts before
you are done. It loads the model the moment it starts listening. At each
short pause it begins an answer to what you have said so far. If you say
nothing more, that answer is already on its way when the full pause ends;
if you go on, it is thrown away. You never see or hear an answer to half a
sentence, and none is kept.

It works only for the built-in local brain (`kind = "direct"`), and only
for what you say with the wake word or the talk key. Symbiont, coding
agents and models in the cloud always wait for your whole sentence: the
first two can act on what they hear, and the cloud would charge for answers
nobody uses. Drafts go only where your messages go anyway. The model works
a little more, so on a laptop you may want it off: `start_early = false`,
or "Start on the answer while you are talking" on the Voice tab.

## Tuning

Under `[voice]`, or on the Voice tab:

| Setting | What it does |
|---|---|
| `silence_seconds` (0.8) | "Pause before it answers": how long a pause ends what you say. If you trail off ("remind me to call my…"), it waits a bit longer. |
| `quick_finish` (off) | "Answer quickly when a request is clearly done": a little faster, but a pause between sentences may cut you off |
| `start_early` (on) | "Start on the answer while you are talking": see [above](#starting-on-the-answer-early) |
| `wake_threshold` | Set when you teach the wake word. Raise it if the bot wakes by accident, lower it if it misses you |
| `check_wake_word` (on) | "Make sure it heard its name": each wake is checked with speech recognition first, which stops most false wakes from TV and talk. Turn it off only if the bot often misses you |
| `check_follow_up` (on) | "Only answer what is said to it": what is heard without the wake word is checked first ([Talk that isn't for the bot](#talk-that-isnt-for-the-bot)) |
| `speech_level` | Lower it if the bot does not hear you |
| `words` | "Names and words it should know", such as `["Hyprland", "Priya"]`, so they are spelled right |

### Words it didn't hear

Speech recognition can make words out of noise: a click, music, the end
of the bot's own voice. Such lines are dropped before they reach the chat:
a sound too short to be a word, a line speech recognition was unsure of
(mean log probability under -1.0, Whisper's own bar), one word or phrase
over and over ("Sm SM SM SM"), and captions Whisper learned from videos
("Thanks for watching"). Run with `ALWAYSBOT_VOICE_DEBUG=1` to see every
line it heard, how sure it was, and why one was dropped.

### How the wake word works

The wake word only listens while someone is talking, so a quiet room costs
almost nothing. When it hears something like "hey <name>", speech
recognition checks the bot's name is really in it before the bot wakes
(it wakes anyway if the check takes longer than 2.5 seconds). Whatever you
said right after the wake word is kept, so "hey <name>, what time is it"
works without a pause. A better Whisper model (below) also makes the check
better.

To measure the wake word with your own voice, room and microphone:

```sh
alwaysbot wake record      # guided, about 15 minutes
alwaysbot wake bench       # wakes, false wakes, first words kept, CPU
```

`wake bench` compares the wake word as it used to work with how it works
now, and `--report file.md` saves the table.

### Which model

The Whisper model decides most of the accuracy. Measured on test
recordings without a GPU (compare the models, not the numbers):

| Model file | Size | Words wrong | Time |
|---|---|---|---|
| `ggml-tiny.en.bin` | 75 MB | 56% | 0.15 s |
| `ggml-base.en.bin` (default) | 142 MB | 39% | 0.25 s |
| `ggml-small.en-q5_1.bin` | 181 MB | 28% | 0.7 s |
| `ggml-small.en.bin` | 466 MB | 26% | 0.8 s |

`ggml-small.en-q5_1.bin` is the best trade on a desktop processor:

```sh
cd ~/.config/alwaysbot/models
curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en-q5_1.bin
```
```toml
[voice]
stt_model = "/home/you/.config/alwaysbot/models/ggml-small.en-q5_1.bin"
```

To measure with your own voice and room, quit the desktop app, then:

```sh
alwaysbot hearing-bench record      # read 20 sentences aloud
alwaysbot hearing-bench run         # words wrong and timings
alwaysbot hearing-bench run --model <file> --model <file>   # compare models
```

`ALWAYSBOT_TIMING=1` prints how long each step of a turn takes.
