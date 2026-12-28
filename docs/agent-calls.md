# Calls from coding agents

Claude Code, Codex and other coding agents can call AlwaysBot while they
work: show you a card, say a line, or ask you something and wait for your
answer. So an agent in a terminal you are not looking at can still reach
you, through the pet on your screen.

It is off until you turn it on, and nothing listens on the network.

## Turning it on

Start the desktop app, then connect the agent once:

```sh
alwaysbot mcp connect claude-code   # or codex
```

This adds AlwaysBot to that agent's own list of MCP servers, for all your
projects, and lets agents call. It counts from the agent's next session on.
Try it by telling the agent: "ask me through alwaysbot which color I like".

Any other agent that speaks [MCP](https://modelcontextprotocol.io/) works
too: `alwaysbot mcp connect other` prints what to add to its settings.

```sh
alwaysbot mcp calls off               # turn every agent down
alwaysbot mcp calls on                # and let them call again
alwaysbot mcp disconnect claude-code  # take AlwaysBot out of the agent
```

The switch is also in the settings window, under Privacy: "Let coding
agents call me".

## What an agent can do

| Tool | What you see |
|---|---|
| `show_card` | A card with a picture, a short value and one line, such as "42 pass" |
| `say` | One short line in the bubble, said out loud when the bot has its voice on |
| `ask_user` | A question on a card, with up to four choices |
| `wait_for_answer` | Nothing new: the agent goes on waiting for a question you have not answered |

Agents decide by themselves when to call. To make it a habit, tell them in
the file they read in every project (`CLAUDE.md`, `AGENTS.md`), for example:
"When you finish a long task or need a decision from me, use alwaysbot."

Every card, line and question names the agent and the folder it works in,
such as "Codex (website)". The name is the one the agent gives itself.

## Answering

Press one of the choices, or **Type an answer** to write your own, or **Not
now** to put the question away; the agent is told which it was. When the
bot reads the question out loud, it listens right after, and you can say
the choice ("the first one") or an answer of your own.

Only those answer an agent. Anything else you type or say goes to the bot
as always, so a "yes" meant for the bot never answers an agent.

A question you leave alone turns into an envelope the bot carries, and
stays open for up to an hour while the agent waits. During do-not-disturb
or a call, cards, lines and questions all wait in envelopes, without a
sound. When the agent is stopped, its open questions go away.

An answer goes to the agent, and from there to the model behind it, like
anything you type to that agent.

## Permissions

Calls go through the same [preset](permissions.md) as the bot's own tools,
whichever brain you use:

| Preset | Cards and lines | Questions |
|---|---|---|
| open | shown | shown |
| ask | ask first: **Yes, once**, **Always** or **No** | shown, since you decide by answering |
| locked | turned down | turned down |

An "always" counts for all agents and is listed in the settings, under
Privacy, where you can take it back.

- **It stays on this computer.** The agent starts `alwaysbot mcp serve`,
  which talks to the desktop app through a socket in AlwaysBot's folder
  that only you can open (a named pipe on Windows).
- **Agents only get these tools.** They cannot read your chat, notes or
  memory, use the bot's tools or hear the microphone. What they send is
  shown as plain text and is not added to the conversation, so the bot's
  brain never reads it.
- **Never through the bot itself.** When a coding agent is also the bot's
  brain, that one gets no tools here, so the bot cannot answer its own
  questions.
- **Only short and only so many.** Texts have a length limit, and an agent
  that calls too often is told to slow down.
- The [activity log](activity.md) notes each call with the agent's name,
  not what it said or what you answered.

Any program running under your account can start `alwaysbot mcp serve` and
give any name. Do not type a password into a question.

## When it does not work

- **"AlwaysBot's desktop app is not running"**: start `alwaysbot-desktop`.
  The terminal face (`alwaysbot face`) does not take calls.
- **The agent does not know the tools**: start a new session, and look at
  `claude mcp list` or `codex mcp list`.
- **Codex stops waiting**: it gives a tool 60 seconds unless
  `tool_timeout_sec` says otherwise. AlwaysBot answers "waiting" before
  that, and the agent can go on with `wait_for_answer`.
