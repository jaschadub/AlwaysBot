# Security policy

AlwaysBot listens to your microphone, remembers things about you and can be
given tools, so security reports are welcome and taken seriously.

## Reporting a vulnerability

Please report it privately, not in a public issue:

1. Open the [Security tab](https://github.com/jaschadub/AlwaysBot/security)
   of this repository.
2. Choose **Report a vulnerability** and fill in the form.

Only the maintainer sees the report. Say what is affected, how to make it
happen, and what an attacker gains. A short proof of concept helps.

You can expect an answer within a week. Once a fix is ready it ships in a
new release, and the advisory is published with credit to you, unless you
would rather not be named.

## Supported versions

AlwaysBot is in beta. Fixes go into `main` and the next release; older
releases are not patched.

| Version | Supported |
|---|---|
| Latest release (0.4.0-rc.1) | Yes |
| `main` | Yes |
| Anything older | No, please update |

## In scope

- The `alwaysbot` and `alwaysbot-desktop` programs and the packages built
  by this repository's release workflow.
- A tool call that runs without the approval or policy that should have
  held it, or a way around the permission presets in `symbiont/`.
- Text, audio, memory or notes leaving your computer when the settings say
  they should not, for example past `cloud_fallback` or a local-only brain.
- The microphone staying open while muted, or "forget" leaving a copy
  behind.
- A character pack that gets AlwaysBot to run code, load something from
  outside the pack, or read files it should not. Packs are meant to be data
  only.
- The signing of release files, or a way to make a file pass the
  `cosign verify-blob` check without it coming from the release workflow.

## Out of scope

- Bugs in the programs AlwaysBot talks to: Symbiont, Ollama, the speech
  servers, and the coding agents (Claude Code, Codex, Cursor, opencode). Report those
  to their own projects. Symbiont's is at
  [ThirdKeyAI/Symbiont](https://github.com/ThirdKeyAI/Symbiont).
- A model saying something wrong or rude, or being talked into asking for a
  tool. The policy and the approval question are the protection; a way past
  them is in scope.
- What a coding-agent brain does with the permissions you gave that agent.
  AlwaysBot's Symbiont policies do not cover coding agents.
- Anyone who can already run programs as your user on your computer.

## How AlwaysBot protects you

The [security page](docs/security.md) in the documentation covers what
stays on your computer, how tools are gated, what a character pack can and
cannot do, and how to check that a download is genuine.
