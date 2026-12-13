# Voice

AlwaysBot is made to be talked to. Say "hey Pixel" (your bot's name, in your
own voice) and it looks up, listens, thinks and answers out loud, with its
mouth moving while it talks. After each reply it keeps listening for a few
seconds, so a conversation needs the wake word only once. And you never
have to wait for it to finish: just talk over it and it stops and listens.

All of the voice runs on your machine:
[rustpotter](https://github.com/GiviMAD/rustpotter) for the wake word,
[whisper.cpp](https://github.com/ggerganov/whisper.cpp) for speech
recognition (built in), the WebRTC echo canceler (built in), and for the
bot's own voice either [Kokoro](https://huggingface.co/hexgrad/Kokoro-82M)
in a local speech server or [Piper](https://github.com/rhasspy/piper). The
models are downloaded once; after that no sound and no text from the voice
leaves your computer. What you said goes, as text, to the brain you chose,
which can be a local model too (see [Running fully local](local.md)).

## Setting up

Voice comes in steps, and each one works as soon as it is in place, without
the ones after it:

| Step | Gives you | Needs |
|---|---|---|
| 1. Ears | Push-to-talk: press the talk key or button, speak, read the answer | A Whisper model |
| 2. A voice | Spoken replies, also to what you type | A Kokoro speech server or Piper; on a Mac the system voice speaks until then |
| 3. A wake word | Hands-free: say "hey Pixel" instead of pressing a key | Settings, Voice, or `alwaysbot wake train` |
| | Talking over the bot | Spoken replies (step 2) |

`alwaysbot doctor` and the Voice part of the desktop face's settings show
which of these work and what each missing one needs.

In the desktop app, Settings under Voice does the first and third steps
for you: **Download speech recognition** fetches the Whisper model,
**Download a voice** fetches Piper's Amy voice (each file is checked
against its known size and checksum before it is used), and **Teach it
"hey <name>"** records you three times and saves the wake word. Each takes
effect at once. The microphone test's bar works before anything is
downloaded. Piper itself is a program you install (below), so **Download a
voice** appears only once the `piper` program is found: until then Settings
shows the command that installs it (`pipx install piper-tts`, on a Mac
`brew install pipx && pipx install piper-tts`). The steps that follow are
the same thing by hand.

With no speech server and no Piper, the bot speaks with the voice your
system brings, so it is never silent for lack of a download:

- **On a Mac** that is the macOS system voice (the one `say` uses, picked in
  System Settings under Accessibility, Spoken Content), always there.
- **On Linux** that is [espeak-ng](https://github.com/espeak-ng/espeak-ng)
  when it is installed (Ubuntu and Debian: `sudo apt install espeak-ng`).
  It sounds plainly robotic; Piper is far nicer.

The system voice goes through AlwaysBot's own speakers like any other, so
the mouth moves, echo canceling works and you can talk over it. `doctor`
and Settings say when it speaks and what to install for Piper. Set
`system_voice = false` under `[voice]` to stay silent instead.

Spoken answers are kept as short as the question allows, usually one
sentence. Sources, links and web addresses are never read out: they stay
in the chat under the answer, and long answers go on the Info Sheet.

1. **Ears.** Get a Whisper model for speech recognition (about 150 MB; on a
   Mac the folder is `~/Library/Application Support/alwaysbot/models`):
   ```sh
   mkdir -p ~/.config/alwaysbot/models && cd ~/.config/alwaysbot/models
   curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin
   ```
   That is enough to talk. Check the microphone with
   ```sh
   alwaysbot mic-test
   ```
   which shows a live level bar with a mark where sound counts as speech,
   then prints what the bot understood. The settings window has the same
   test under Voice ("Say something"): it stops by itself when you pause, and Stop
   ends it with what you said so far. Then press the microphone button on
   the face, Ctrl+L in the terminal face, Enter in `alwaysbot listen`, or a
   key bound to `alwaysbot-desktop --talk` (the way to go on
   [Wayland](wayland.md)). Replies appear as text.
2. **A voice.** Start a Kokoro speech server, which runs in Docker and
   downloads a few GB (see
   [Which voice](#which-voice)), use Piper, or both. For Piper install the
   `piper` program and get a voice (skip both when you only use Kokoro, but
   then the bot is silent whenever the speech server is not running):
   ```sh
   pipx install piper-tts         # Ubuntu and Debian: sudo apt install pipx first; Mac: brew install pipx
                                  # or: pip install piper-tts; Arch has piper-tts in the AUR
   piper --help                   # the program must be on your PATH under this name
   cd ~/.config/alwaysbot/models
   curl -L -o voice.onnx https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx
   curl -L -o voice.onnx.json https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx.json
   ```
   If your `piper` has another name or place, set `voice.piper` to it.
   Ubuntu's and Debian's `piper` package is a different program (a gaming
   mouse tool) of the same name; do not install that one. When only the
   program is missing, `doctor` and the bot say so ("the Piper voice is in
   place, but `piper` is not installed") with the command to install it.
3. **A wake word.** The bot records you saying "hey <name>" a few times, so
   the wake word is your bot's own name in your own voice:
   ```sh
   alwaysbot wake train
   ```

The desktop face and `alwaysbot face` pick up each step by themselves the
next time they start (or when the settings are saved). To talk without a
face, run `alwaysbot listen`: say the wake phrase (or press Enter), wait for
the chime and speak. After each reply the bot keeps listening for a few
seconds so you can go on without the wake phrase.

## Answering back without the wake word

After the bot has said its answer out loud, it keeps listening for a little
while (8 seconds by default): the face and the pet show their listening look
and you just answer back, no "hey Pixel" needed. What you say then is
handled exactly like a request after the wake word, and that answer opens
the next window, so a back-and-forth flows by itself. When you stay quiet
the window closes without a sound and the bot waits for its wake word again.

There is no window

- when the answer was not said out loud: you typed the question, there is
  no voice, or the bot is muted, on a call, in do-not-disturb or in
  [text-only chat](#text-only-chat),
- while a video plays (see [Music and video](#music-and-video)),
- when you stopped the bot (Esc, the stop button) or talked over it, which
  starts listening right away anyway.

The microphone opens only once the bot's voice has stopped, and the first
moment after that is not listened to, so the end of its own voice in the
room does not count as you. Speech in the window also has to be as loud as
talking over the bot needs (`talk_over_level`, raised by itself with the
echo that is left over). The window's length is `follow_up_seconds` under
`[voice]`, "Listen for an answer" in the settings window (0 turns it off);
"Keep listening after a reply" (`follow_up` under `[bot]`) turns it off
too. The same listening without the wake word is used when the bot asks you
something, such as "Shall I summarize it?" about a file you dropped on it.

## Talking over the bot

You never have to wait for the bot to finish. Any of these cuts it off, also
while it is still thinking, and it listens to you instead:

- just start talking while it speaks (`voice.talk_over`, on by default). It
  stops and records what you say from your first word, no wake phrase
  needed,
- say the wake phrase,
- press Ctrl+L in the terminal face, or the microphone button on the desktop
  face,
- press the hotkey, Ctrl+Alt+Space, from any window while the desktop face
  runs (`voice.hotkey`; empty turns it off). This works on X11 only,
- run `alwaysbot-desktop --talk`, which tells the running face to listen.
  Bind a key to it in your desktop's shortcut settings and you have a talk
  key that works everywhere, [Wayland](wayland.md) included.

Esc, or the stop button, just makes it quiet without listening.

### Echo canceling

Talking over the bot works on speakers because AlwaysBot cancels its own
echo: it knows what it plays and takes that sound out of what the microphone
hears, with the echo canceler from WebRTC (AEC3) built in, so nothing needs
setting up. The wake word hears through it too. With a headset, or when your
desktop already cancels echo, turn `voice.echo_cancel` off (also in the
settings).

### Checking it in your room

`alwaysbot echo-test` measures how well it works in your room: the bot
talks twice, once while you stay quiet and once while you talk over it, and
the test prints how loud its echo is before and after canceling, how loud
your voice is, whether the bot would stop, and a `voice.talk_over_level` to
use if the current one does not fit (0.02 by default; the bar also rises by
itself with echo that is left over). If the bot stops by itself, raise it; if
it ignores you, lower it. To watch it live, start the face from a terminal
with `ALWAYSBOT_VOICE_DEBUG=1`: twice a second while the bot talks it prints
the loudest sound heard, the echo left, the level needed and how long you
have been talking. `alwaysbot doctor` says whether talking over is on.

### Echo canceling for the whole desktop

PipeWire can also cancel echo for the whole desktop, which helps calls in
other programs too. Load its module and make its devices the default:

```sh
pactl load-module module-echo-cancel aec_method=webrtc \
  source_name=echo_cancel_source sink_name=echo_cancel_sink
pactl set-default-source echo_cancel_source
pactl set-default-sink echo_cancel_sink
```

Then set `echo_cancel = false` under `[voice]` so the echo is not canceled
twice. `pactl unload-module module-echo-cancel` undoes it; a file in
`~/.config/pipewire/pipewire.conf.d/` makes it stay (see PipeWire's
`module-echo-cancel` documentation).

## Which voice

| Voice | Sounds | Needs |
|---|---|---|
| Kokoro | Natural, the best you can run at home today | A local speech server and a reasonably fast processor or any GPU |
| Piper | Clear but plainly synthetic | Almost nothing; fine on old laptops and small boards |
| System voice | macOS: fair; espeak-ng: robotic | Nothing on a Mac; `espeak-ng` on Linux |

The bot uses Kokoro whenever a speech server answers, Piper otherwise, and
the system voice when neither can speak (`voice.engine = "auto"`). Set
`engine` to `"server"` or `"piper"` to pin one; a pinned engine never falls
back to the system voice.

Kokoro runs in a speech server with an OpenAI-style `/v1/audio/speech`
endpoint. [Kokoro-FastAPI](https://github.com/remsky/Kokoro-FastAPI) is one:

```sh
docker run -d --restart unless-stopped --name kokoro \
  -p 127.0.0.1:8880:8880 ghcr.io/remsky/kokoro-fastapi-cpu:latest   # or the -gpu image
```

`127.0.0.1:` keeps the server reachable from this computer only (without it,
Docker opens the port to your whole network), `-d` runs it in the background
and the restart policy brings it back after a reboot.

That is all; the defaults under `[voice.server]` match it. Pick another voice
in the desktop face's settings, or with `voice = "am_michael"` (the server
lists them at `/v1/audio/voices`), and
point `url`, `model` and `sample_rate` elsewhere to use any other server that
speaks the same protocol. If replies come out slowly on your machine, switch
to Piper.

### Hearing a voice before you pick it

In the settings window, "Preview this voice" under the voice choice says a
short line ("Hi, I'm Pixel. This is how I sound.") in the voice picked
there, before you save anything. It plays through the bot's own speakers,
so it stays quiet, and says why, while the bot is muted, on a call, in
do-not-disturb or in text-only chat, or while it is busy talking or
listening. When the voice is missing it says what to install.

## A second language

If you speak two languages, the bot can follow you in both: ask in English
and it answers in English, ask in German and it answers in German, in a
German voice. Speech recognition tells the two apart each time you speak
(only those two are considered), the brain is told which one you used, and
the answer is said in the voice for that language. Typed messages and the
wake word stay as they are.

1. Use a Whisper model that knows more than English (no `.en` in its
   name), for example:
   ```sh
   cd ~/.config/alwaysbot/models
   curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin
   ```
   and point `stt_model` at it. With an English-only model the second
   language is ignored.
2. Get a Piper voice for the second language from
   [the Piper voices](https://huggingface.co/rhasspy/piper-voices/tree/main)
   (each language has a folder; take both the `.onnx` and the `.onnx.json`
   file). For German:
   ```sh
   sudo apt install curl          # if it is missing
   cd ~/.config/alwaysbot/models
   curl -LO https://huggingface.co/rhasspy/piper-voices/resolve/main/de/de_DE/thorsten/medium/de_DE-thorsten-medium.onnx
   curl -LO https://huggingface.co/rhasspy/piper-voices/resolve/main/de/de_DE/thorsten/medium/de_DE-thorsten-medium.onnx.json
   ```
   It needs the `piper` program from step 2 of [Setting up](#setting-up),
   also when the bot's usual voice is Kokoro.
3. Pick "Second language" and "Voice for the second language" in the Voice
   tab of the settings window (with "Preview this voice" to hear it), or
   write it in the configuration:
   ```toml
   [voice]
   language = "en"
   second_language = "de"
   second_voice = "de_DE-thorsten-medium.onnx"   # a file in models/, or a full path
   stt_model = "/home/you/.config/alwaysbot/models/ggml-small-q5_1.bin"
   ```

Without `second_voice` the usual voice says both languages, usually with an
accent. Telling the languages apart costs a little time for each request,
one extra pass of the speech model over what you said.
For now it works in the desktop app; `alwaysbot face` and `alwaysbot listen`
recognize both languages but do not tell the brain which one you used.

## Text-only chat

Sometimes you just want to type. Text-only chat turns the audio off both
ways: the microphone stays closed (no wake word, no push-to-talk, no
talk-over) and replies are only written, never spoken. The face, the pet
and their chat work as usual, and the choice is kept for the next start.

Switch it any of these ways:

- type `/text` in the chat of the desktop face, the pet or the terminal
  face, and `/text` again to bring voice back;
- "Text-only chat on/off" in the tray menu;
- "Text only" at the top of the Voice tab in the settings window;
- `alwaysbot text-only on` or `off` from a terminal (without either it says
  whether it is on); a desktop face that is running follows at once;
- `alwaysbot-desktop --toggle-text-only`, `--text-only-on` or
  `--text-only-off`, for a key bind;
- `text_only = true` under `[voice]` in the configuration file.

Turning it on closes the microphone and the speakers at once, and no voice
model is loaded while it is on. Turning it off in the desktop face loads the
voice again a moment later; the terminal face gets its voice back the next
time it starts. `alwaysbot listen` refuses to start while text-only chat is
on, and `alwaysbot doctor` says that it is on.

This differs from the microphone switch, which keeps the voice loaded so it
is back instantly, and from do-not-disturb, which follows quiet hours.
`--no-voice` on `alwaysbot-desktop` or `alwaysbot face` is the same for one
run only.

## On a call

The desktop face and the pet mute themselves while you are on a call: no
wake word, no listening, nothing said out loud, so the bot neither hears your
meeting nor talks into it. Typing to it still works, and its answers are
shown instead of spoken. About 15 seconds after the call ends it listens
again by itself. The caption under the face reads "muted for a call", and
the chat says when it muted and when it came back.

A call is any other program that records from a microphone, or has a camera
open or takes video (sharing your screen counts): Zoom, Meet or Teams in a
browser, Discord, Slack huddles, Signal and so on, without a list of names.
Something has to look like a call for a few seconds before the bot mutes,
so a browser that only checks the microphone for a moment is ignored.

What it looks at, every three seconds:

- which programs hold a recording stream, read from PipeWire with
  `pw-dump` (package `pipewire-bin`) or, without it, from the sound server
  with `pactl` (package `pulseaudio-utils`);
- which of your programs have a camera (`/dev/video*`) open, read from
  `/proc`.

That is the same list your desktop's microphone indicator shows. No sound
from other programs is read, the bot never opens the microphone to find
out, and none of it goes to the brain or leaves your computer. Not counted:
AlwaysBot itself, the sound system's own streams (a system-wide echo
canceler, loopbacks), volume meters such as `pavucontrol`, effects such as
EasyEffects, and recordings of what the speakers play.

This mute is separate from the microphone switch. It is never saved, and it
gives back whatever you had before: muted by hand before the call, the bot
stays muted after it. During a call the talk key and button only tell you
that it is muted, and unmuting by hand waits for the call to end.
Do-not-disturb and text-only chat work as before; with text-only chat on
there is nothing to mute, so calls are not looked for at all.

Check what it sees with `alwaysbot calls` (once) or `alwaysbot calls
--watch` (says when a call starts and ends); `alwaysbot doctor` says whether
it can tell at all. Settings, under `[voice]`:

| Setting | Default | Meaning |
|---|---|---|
| `mute_during_calls` | `true` | "Mute while I'm on a call" in the settings window |
| `call_end_seconds` | `15` | how long after a call it waits before listening again |
| `call_ignore` | `[]` | programs that are never a call, such as `["obs", "audacity"]`, matched against the program's name |

Only on Linux for now, and only in the desktop app (`alwaysbot face` and
`alwaysbot listen` do not mute for calls). A program that keeps the
microphone open all the time, such as a dictation tool, keeps the bot muted:
add it to `call_ignore`. Virtual machines (virt-manager, QEMU, GNOME
Boxes, VirtualBox, VMware), which hold the microphone for the guest while
they run, are never taken for a call. `alwaysbot calls` shows which
program it takes for a call. A call on another device, such as your phone, is
not noticed; use the microphone switch or do-not-disturb for that.

## Music and video

The desktop app notices when music or a video plays, and acts on it:

- **Don't talk over a video.** While a video plays, answers to typed
  questions only show in the chat, and reminders arrive quietly. Ask out
  loud and it still answers out loud, since you asked.
- **Harder to wake.** While music or a video plays, the wake word has to be
  a surer match (`wake_threshold` plus 0.15, at most 0.95), so lyrics and
  dialogue do not wake it. Push-to-talk and the button work as always.
- The pet dances now and then to music and settles down during a video
  (see [pet mode](pet-mode.md#music-and-video)).
- **Now playing.** While music plays, or a player holds a song paused, the
  pet's chat shows the song's title and artist with previous, play/pause
  and next buttons, sent to that player over MPRIS.
- **Pause the music while you talk.** When it hears its name or the talk
  key, the music pauses and plays again once the answer is done. A player
  that does not speak MPRIS is turned down (`wpctl set-volume`) instead and
  turned back up after. Typed questions leave the music alone.

**How it knows.** Every two seconds it asks the players on the session
bus (MPRIS, the same thing your desktop's media controls use) whether they
are playing. Spotify, Rhythmbox, VLC, mpv (with its MPRIS plugin) and the
browsers (Firefox, Chrome, Chromium, Brave and others) all answer. When no
player answers, it looks at PipeWire's playback streams (`pw-dump`) for
known players and streams that say they carry music or a film. A paused
player does not count.

**Music or video** is a guess, made like this:

1. A file whose name ends in an audio extension (`.mp3`, `.flac`, ...) is
   music; in a player, a video extension (`.mkv`, `.mp4`, ...) is video.
2. A known music player (Spotify, Rhythmbox, Lollypop, Strawberry, ...)
   plays music; a known video player (VLC, mpv, Totem, Celluloid, ...)
   plays video.
3. In a browser, a music site (YouTube Music, Spotify, SoundCloud,
   Bandcamp, Deezer, Tidal, ...) or a page that names an album is music.
   Anything else in a browser counts as video, so a song on plain YouTube
   counts as video.
4. Any other player counts as music.

Music has to play for about two seconds before it counts, and the gap
between two songs changes nothing; it stops counting about six seconds after
the music stops. A video counts after two seconds and ends about eight
seconds after it is paused.

**Privacy.** Only what players already tell every program on your desktop
is read: that they play, and what they play as far as telling music from
video goes (the address or file, and whether there is an album). Titles and
artists are not kept, put in the journal or memory, or given to the
brain; they are shown only in the "now playing" line, and reach the brain
only if you turn on `share_now_playing` ("what song is this?"). No sound is recorded or analyzed, and nothing of this leaves your
computer. Your phone's music, shown through KDE Connect, is not counted.

Check what it sees with `alwaysbot media` (once) or `alwaysbot media
--watch`; `alwaysbot doctor` says whether it can tell at all. Settings,
under `[voice]` (the Voice tab) and `[bot]` (the Pet tab):

| Setting | Default | Meaning |
|---|---|---|
| `quiet_during_video` | `true` | "Don't talk over a video" |
| `stricter_wake_during_media` | `true` | "Harder to wake while music or a video plays" |
| `pause_music_on_wake` | `true` | "Pause the music while I talk to it" |
| `now_playing` | `true` | "Show the song under the pet's chat" |
| `share_now_playing` | `false` | "Tell the brain what's playing": the title and artist go with each question, which may go to a cloud brain |
| `media_ignore` | `[]` | players never counted, such as `["firefox"]`, matched against the program's name |
| `pet_music` (`[bot]`) | `true` | the pet dances now and then to music |
| `pet_video` (`[bot]`) | `true` | the pet settles down to watch a video |

Only on Linux for now, and only in the desktop app.

## Microphone and speakers

The bot uses the system's default microphone and speakers. With PipeWire or
PulseAudio, which is nearly every desktop, the sound server shares the
devices between programs and decides which one is used: choose the
microphone and speakers in your desktop's sound settings (`pavucontrol`, or
`wpctl status` and `wpctl set-default <id>`) and leave `input_device` and
`output_device` unset. A sound card named directly (`hw:` or `plughw:`)
allows only one program there: AlwaysBot would take it away from the sound
server and every other program, so `doctor` warns about such a name and the
settings put the system default back when saved. Should a named device not
be available, or be busy, the bot says so and uses the default instead of
going silent.

Without a sound server, `alwaysbot devices` lists the sound cards under
readable names and shows the line to put under `[voice]`, such as
`input_device = "USB Webcam"`; the desktop face's settings have the same
list. `alwaysbot devices --all` prints every name ALSA offers.

## Tuning

When you pause mid-thought, the bot answers once you have been quiet for
`silence_seconds` (0.8 by default; "Pause before it answers" in the
settings). If what it heard trails off, such as "what is…" or "remind me to
call my", it keeps listening a few more seconds for the rest instead of
answering the piece, and answers what it has if nothing more comes.

Tuning lives under `[voice]` in the configuration: raise `wake_threshold` if
the bot wakes by accident, lower `speech_level` if it does not hear you (in a
quiet room the bot already lowers it by itself, down to about a fifth, and
raises quiet recordings before recognizing them; noise that starts while you
talk, such as an air conditioner, neither cuts you off nor keeps it
listening), and
set `language` plus a multilingual Whisper model for other languages.

Talking over the bot is new and has so far been checked mostly on recorded
and simulated sound; reports from real rooms and microphones are welcome.

## Speed and accuracy

How the bot hears you, from your last word to the text it acts on:

- **End of speech.** A small voice detector (earshot, built in) tells your
  voice from fans, hum and keyboards, so noise neither starts a recording
  nor keeps one going, and a voice much quieter than yours (a television,
  someone in the next room) does not hold it open either. The pause that
  ends what you say is still `silence_seconds`.
- **Recognizing during the pause.** After 0.3 s of quiet the bot already
  recognizes what you said, so when the full pause ends the text is ready
  and the answer starts at once. If you go on talking, it recognizes again.
- **Quick answers** (`quick_finish`, off by default; "Answer quickly when a
  request is clearly done" in the settings): when the text recognized
  during that short pause is a whole question or request, the bot answers
  right then instead of waiting the full pause. About a quarter second
  faster, but a pause between two sentences ("Turn on do not disturb. …
  And play some music.") can end your request after the first.
- **Words to expect.** The bot's name and `words` under `[voice]` (in the
  settings: "Names and words it should know") are handed to Whisper, which
  then spells them the way you wrote them instead of mishearing them:
  ```toml
  [voice]
  words = ["Hyprland", "Ollama", "Priya"]
  ```
- **Whisper settings.** Whisper normally reads 30 seconds of audio for every
  request; the bot lets it read only what was recorded, which is several
  times faster for short requests at the same accuracy.

### Which model

The model file decides most of the accuracy. Measured with
`alwaysbot hearing-bench` on 98 synthetic test recordings (six accents and
speeds; clean, a quiet microphone, a fan and a television), on a 4-core cloud
machine without a GPU, with the bot's settings above. Synthetic voices are
harder than real ones, so the error rates are higher than you should see;
compare the models, not the numbers:

| Model file | Size | Words wrong | Recognition (median) |
|---|---|---|---|
| `ggml-tiny.en.bin` | 75 MB | 56% | 0.15 s |
| `ggml-base.en.bin` (default) | 142 MB | 39% (36% with words to expect) | 0.25 s |
| `ggml-small.en-q5_1.bin` | 181 MB | 28% (24% with words to expect) | 0.7 s |
| `ggml-small.en.bin` | 466 MB | 26% | 0.8 s |
| `ggml-large-v3-turbo-q5_0.bin` | 547 MB | 36% | 3.8 s |

`ggml-small.en-q5_1.bin` is the best trade on a desktop processor: about a
third fewer misheard words than the default for half a second more, most of
which the recognizing during the pause hides. Get it next to the default
model and point `stt_model` at it:

```sh
cd ~/.config/alwaysbot/models
curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en-q5_1.bin
```
```toml
[voice]
stt_model = "/home/you/.config/alwaysbot/models/ggml-small.en-q5_1.bin"
```

The large model needs a graphics card to be quick, which these builds do not
use yet.

### Measuring it with your own voice

The numbers that count are the ones from your microphone, your room and
your voice. Quit the desktop face (it holds the microphone), then:

```sh
alwaysbot hearing-bench record            # read 20 sentences aloud, one at a time
alwaysbot hearing-bench run               # words wrong, pauses, time to text
alwaysbot hearing-bench run \
  --model ~/.config/alwaysbot/models/ggml-base.en.bin \
  --model ~/.config/alwaysbot/models/ggml-small.en-q5_1.bin   # compare models
```

Recordings go to `hearing-bench` in AlwaysBot's folder, and `record` adds
to them each time. `run` replays them through the same end-of-speech
detection and recognition the bot uses and reports, per model, the share of
words misheard, how often it cut you off, how long after your last word it
noticed you stopped, how long recognition took and how long until the text
was ready. Useful switches: `--quick on|off` (quick answers), `--silence 0.6`
(another pause), `--untuned` (Whisper's own settings, for comparison),
`--loudness-only` (end of speech the old way), `--prompt ""` (no words to
expect) and `-v` (every recording, not only the misheard ones). Any folder
of 16-bit WAV files with a `.txt` of what was said beside each works too.

`ALWAYSBOT_TIMING=1` prints, while you use the bot, which model it loaded and
when the text was ready in each turn.
