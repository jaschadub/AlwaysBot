# Permissions

What the bot may do is a Cedar policy in the Symbiont project, not code.
Pick a preset with a command or under "Tools" in the desktop settings:

```sh
alwaysbot symbiont permissions open     # tools that only read run; tools that change something ask first (default)
alwaysbot symbiont permissions ask      # every tool asks first
alwaysbot symbiont permissions locked   # talk only
alwaysbot symbiont permissions          # which one is on
```

Restart `symbi up` after switching. The presets overwrite
`policies/alwaysbot.cedar`. Put your own rules in another `.cedar` file next
to it; a `forbid` always wins. The starter tools read, list and search files
in folders you share through `[sandbox.roots]` in `symbiont.toml`. Every tool
call lands in Symbiont's audit journal.

**Asking first.** A tool that changes something (any web call but `GET`)
always asks, whatever the preset, and so does a tool marked
`risk_tier = "high"` (such as a program's MCP tool, unless it clearly only
looks things up; see [tools](tools.md)). Under `ask` every tool does. Symbiont
itself holds such a call until you answer, so the bot cannot skip the
question: the tool's manifest carries `human_approval = true`, and the `ask`
policy refuses any tool call that arrives without an approval, even one
whose manifest was added by hand without the flag.

Web tools that only look something up but carry the model's words (the
search, the page reader, most web APIs you add) have the flag too, once the
project has its API token. Under `open` AlwaysBot answers for them itself, in
about a second, and they only become a question when the same reply already
read something of yours ([why](security.md)). `alwaysbot symbiont up` brings
the tools of an older project in line.

The question shows in the desktop face's chat with **Allow** and **Deny**
buttons, along with everything the model wants to send, one line for each
value and where it goes first (addresses, files, links, amounts):

> Pixel wants to use set_light with:<br>
> &nbsp;&nbsp;room: kitchen<br>
> Allow it?

A call too long to show in full (over 8,000 characters) says how much is
missing and can only be allowed once.

<p align="center">
  <img src="images/ask-first.png" width="560" alt="The chat in the dark and light look with a question from the bot, wanting to use set_light for the kitchen, and Allow and Deny buttons">
</p>

Answer with a button, by typing yes or no, or out loud: with a voice the bot
says "May I use set light? Say yes or no." and listens once it has said it.
It speaks only the tool's name, never what the model filled in, so a reply
cannot make the bot say "yes" to itself. Anything that sounds like no is a
no. A yes counts only when it is all you said: "yes, please" is one, "ok,
what's the weather?" is not, and the bot asks for a clear answer. No answer within a minute
(`ask_seconds` under `[brain.symbiont]`) counts as no. Under `locked` held
calls are turned down without asking.

**Once, always, never.** In the desktop face and the pet the question comes
up as a small card the bot holds, with what the call sends, the tool and
where it reaches
("Reaches api.open-meteo.com", "your shared folders" or "this computer"),
with four answers: **Yes, once**, **Always**, **No** and **Never**. Typed,
"always" or "every time" means always and "never" means never. A spoken
"always" allows that one call only, since anyone in the room, or on the
television, could have said it. An always or never is kept per tool in `standing-answers.json` in AlwaysBot's
folder, and the next held call of that tool is answered the same way without
asking, with a line in the chat saying so. Symbiont still holds the call and
journals the answer; AlwaysBot only answers for you. Settings lists every
kept answer under Tools with an **Ask again** button that drops it. An
always also ends when the tool changes or is turned off. Under
`locked` nothing is allowed, whatever was said before.

Every answer, and every tool that ran, goes into the
[activity log](activity.md) with the permission that allowed it: the
preset, "you allowed once", "standing answer: always" and so on. Ask "what
have you done today?" to see it.

**In the terminal.** The terminal face (`alwaysbot face`) and
`alwaysbot chat` ask too, with the same rules: kept answers are used without
asking, `locked` turns calls down, and no answer within `ask_seconds` is no.
The question shows in the chat with where the tool reaches and the keys that
answer it:

> Pixel wants to use set_light with:<br>
> &nbsp;&nbsp;room: kitchen<br>
> Allow it? It reaches this computer. [y yes · a always · n no · N never]

Press `y` for yes this time, `a` for always, `n` for no and `N` (capital) for
never. In the face the keys answer while the input line is empty; in
`alwaysbot chat` type the letter and Enter (a typed "yes" or "never" works
too). Closing the chat or stopping the reply (Esc in the face) turns the call
down. The terminal asks in writing only, never out loud. `alwaysbot chat
"message"` asks when its input is a terminal and otherwise turns held calls
down, since nobody is there to answer.

From another terminal, `alwaysbot approvals` lists what waits, and
`alwaysbot approvals allow <id>` or `deny <id>` answers.

**The clipboard, the screen and notifications.** These are read by
AlwaysBot itself, not by a tool, and ask on the same card: reading the
clipboard offers **Yes, once**, **Always** and **No** (an always is kept per
place, "clipboard to cloud" and the like, in the same `standing-answers.json`
and listed under Privacy); a screenshot asks every time and has no always;
notifications are off unless you turn them on, and reach a brain in the
cloud only after asking. Each card names the brain that will see it and
where it runs. See [Clipboard, screen and notifications](context.md).

**Calls from coding agents.** The preset also counts for coding agents you
let call the bot, with any brain: open shows their cards and lines, ask
asks first, locked turns them down. See
[Calls from coding agents](agent-calls.md#permissions).

AlwaysBot answers through Symbiont's runtime API (`/api/v1/approvals` on
port 8080), which needs the token `symbi up` was started with in
`SYMBIONT_API_TOKEN`. `alwaysbot symbiont init` keeps it in the Symbiont
project's `.env`, where both programs read it; `ALWAYSBOT_SYMBIONT_API_TOKEN`
(`api_token_env`) in AlwaysBot's environment overrides it. Without it nothing can be approved and such calls are
refused once Symbiont's own wait (two minutes) runs out. That token can
approve anything held, so keep it like a password. A tool may never point
at the runtime itself; `tools add-api` refuses its addresses.
