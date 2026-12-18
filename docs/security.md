# Security

AlwaysBot hears your microphone, remembers things about you and can be
given tools. This page says what it does to keep that safe, where the
limits are, and how to report a problem.

## Reporting a vulnerability

Please report security problems privately, not in a public issue: open the
repository's [Security tab](https://github.com/jaschadub/AlwaysBot/security)
and choose **Report a vulnerability**. Only the maintainer sees the report.
What is in scope and which versions get fixes is in
[SECURITY.md](https://github.com/jaschadub/AlwaysBot/blob/main/SECURITY.md).

## Local first

Wake word, speech recognition, echo canceling, memory and notes search
always run on your computer. The voice and the brain run there too when you
pick Kokoro or Piper and a local model. Nothing else is sent anywhere unless
you choose a cloud brain, a remote speech server or a web tool.
[Running fully local](local.md) lists what runs where.

When a brain is in the cloud, AlwaysBot says so: the desktop chat tags every
reply with where it was answered, and `alwaysbot doctor` prints where each
part runs. A cloud fallback behind a local brain gets only your question by
default, without your memory, notes, location or the conversation so far
(`cloud_fallback`, see [Brains](brains.md#a-fallback-brain)).

AlwaysBot itself opens no network port. The desktop face takes commands
from the terminal through a socket in its own folder, and the helpers it
starts listen on `127.0.0.1` only.

## The microphone

- **Mute** closes the microphone device, it does not just ignore it. Mute
  is remembered across restarts, and if that setting cannot be read the
  bot starts muted.
- **Do-not-disturb** also closes the microphone; it opens only while you
  hold push-to-talk.
- Without a wake word the microphone is open only while you record, or while
  a reply plays that you may talk over.
- During a video call the bot mutes itself, so it neither hears nor talks
  into your meeting ([On a call](voice.md#on-a-call)).
- Speech is turned into text on your computer and the audio is not saved.
  The only recordings kept are the wake word samples you make with
  `alwaysbot wake train` or in Settings: the wake word itself (`wake.rpw`)
  and the takes it was built from (`wake.takes/`), so a newer engine can
  rebuild it without asking you to record again. Deleting `wake.takes/` is
  safe; the wake word keeps working. [Text-only chat](voice.md#text-only-chat) turns
  audio off both ways.

## Memory

Memory is a SQLite file in AlwaysBot's folder (`~/.config/alwaysbot`).
Asking the bot to forget something removes every copy it can reach: the
saved fact, past turns that mention it, sentences of the journal, and lines
it wrote to your notes. `/private` turns saving off until you end it; the
brain you chose still receives each message. A coding-agent brain keeps its own logs, which AlwaysBot cannot
erase. See [Memory and notes](memory.md).
A [backup](backup.md) leaves the Symbiont project's tokens and keys out
unless you ask, is readable only by you, and is checked whole (no paths
out of AlwaysBot's folder, no links, checksums) before a restore writes
anything.

## Tools and permissions

Tools run only with the Symbiont brain, inside a local
[Symbiont](https://symbiont.dev) runtime, never inside AlwaysBot:

- What a tool may do is a Cedar policy that you pick and can read
  ([Permissions](permissions.md)). A `forbid` always wins.
- A tool that changes something asks you first, and Symbiont holds the call
  until you answer, so the model cannot skip the question. The bot speaks
  only the tool's name when it asks, so a reply cannot make it say "yes" to
  itself. No answer counts as no.
- File tools see only the folders you share in `[sandbox.roots]`.
- Web APIs are added one at a time, each with its own address and method
  ([Time, weather and web APIs](tools.md)).
- Every tool call is written to Symbiont's audit journal.
- AlwaysBot keeps its own [activity log](activity.md) in plain words: each
  tool that ran, each ask-first answer, each file handed to it, each
  message that went to a brain off this computer, and which permission
  allowed it. It keeps short labels only, never what was said, and only
  the kind of thing in a private conversation.

The `direct` and API brains get no tools at all. A coding-agent brain
(Claude Code, Codex, Cursor, opencode) runs as its own program, signed in as you,
with the permissions you set up for that agent; AlwaysBot adds no
permission flags and its Symbiont policies do not apply. Whatever you let
the agent do on its own, such as searching the web, running commands or
editing files, the bot can do too, also from a spoken request. Since
nobody answers the agent's own questions, anything it would ask about is
refused. Allow only what you want the bot to do
([What a coding agent may do](brains.md#what-a-coding-agent-may-do)).
AlwaysBot hands it the prompt as a plain argument, never through a shell.

## Character packs

A [character pack](pet-mode.md#characters) is data only. AlwaysBot never
runs anything from a pack:

- the manifest is read into fixed fields and checked;
- pictures are shown as images, and SVG files with scripts, event
  attributes or links outside the picture are refused;
- files are kept small (256 KB each, 1 MB a pack);
- the animations belong to AlwaysBot, so a pack only draws.

`alwaysbot character check <folder>` runs the same checks as loading.

## Checking a download

Every release file is signed by the repository's release workflow with
[cosign](https://docs.sigstore.dev/), without a long-lived key, and the
signature is recorded in Sigstore's public transparency log. The command to
check a file before installing it is in
[Install](install.md#checking-a-download). A file that passes was built by
that workflow from that release's tag and has not changed since.
