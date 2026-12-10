# Time, weather and web APIs

**Time and date.** Every request tells the bot the day, the date, the time
and your time zone from your computer's clock. That works with every brain
and needs no tool. Set `location = "Lisbon, Portugal"` under `[bot]` (or
"Where you are" in the desktop settings) and it also knows where you are, so
"what's the weather?" needs no place. The location is sent to whichever
model answers; leave it empty if you would rather not.

**Tools** are how the bot reaches anything beyond the conversation. They
exist only for the Symbiont brain, because Symbiont is what keeps them in
bounds. `alwaysbot tools list` shows each tool and exactly what it reaches:

| Tool | Reaches |
|---|---|
| `find_place` | `GET https://geocoding-api.open-meteo.com/v1/search` |
| `weather` | `GET https://api.open-meteo.com/v1/forecast` |
| `list_files`, `read_file`, `grep_files` | The folders you shared, read only |

Weather comes from [Open-Meteo](https://open-meteo.com), which needs no
account or key. The place name or coordinates you ask about are sent there.

**Your own API** becomes a tool with one command and no rebuild:

```sh
alwaysbot tools add-api stock_quote \
  --url "https://api.example.com/v1/quote/{symbol}?currency={currency}" \
  --description "Latest price of a stock by its ticker symbol." \
  --key-env STOCK_API_KEY
```

Restart `symbi up` (with `STOCK_API_KEY` set in its environment) and the bot
can use it. `alwaysbot tools remove stock_quote` takes it away again.

**A tool that changes something** takes `--method` and, for a body, JSON with
the arguments inside its strings. It asks you before every call:

```sh
alwaysbot tools add-api light_on --local --method POST \
  --url "http://192.168.1.20:8123/api/services/light/turn_on" \
  --body '{"entity_id": "light.{room}"}' \
  --description "Switch on the light in one room." \
  --key-env HOME_ASSISTANT_TOKEN
```

How this is kept tight:

- Each web tool is bound to **one address**: one host, one path, a `GET`
  request and the query keys in the address you gave. The host is fixed
  text; the model cannot choose where a request goes. There is no "fetch any
  URL" tool.
- **Keys never reach the model.** You name the environment variable; Symbiont
  reads it and adds the header itself. The key is not in the tool's
  description, the prompt, the configuration or the logs, and a response that
  echoes it back is withheld.
- **Your own network is off limits** unless you say so. Addresses on this
  computer or the home network (localhost, 192.168.x.x, 10.x.x.x, cloud
  metadata addresses) are refused. `--local` allows exactly one such address
  and port, given by its number, for something like Home Assistant:
  `--url "http://192.168.1.20:8123/api/states/{entity}" --local`.
- Addresses must be `https://` (plain `http://` only with `--local`).
  Redirects are not followed, and each tool has small limits on how often it
  may be called and how much it may send and receive.
- What the model fills in is checked before anything is sent: an argument
  is one word of letters, digits and `._~-` unless you mark it as free text
  with `--text`, and free text can only go in the query or the body. In a
  body, arguments must sit inside JSON strings, where Symbiont escapes them.
- Tools read (`GET`) unless you give `--method`. Any other method means the
  tool **asks you first**, every time, in every preset.
- On top of all this the [permissions](permissions.md) decide whether a tool
  may run at all: `locked` turns every tool off, and a `forbid` line turns
  off one.

A Symbiont project made before these tools existed gets them by running
`alwaysbot symbiont init` again; it adds what is missing and keeps your
edits.

## Calendar and mail

The bot can read a Google calendar and search Gmail through
[gog](https://github.com/openclaw/gogcli), an open source (MIT) command
line tool for Google services. Both are off until you connect them, and
mail is a separate switch:

```sh
alwaysbot google connect calendar   # "what's on tomorrow?"
alwaysbot google connect mail       # "any mail from the landlord?"
alwaysbot google status
alwaysbot google off mail           # or calendar; without a name, both
```

`connect` checks that gog is installed and signed in to an account that may
use that service (`--account you@gmail.com` picks one when gog knows
several), then adds the tool. Restart `alwaysbot symbiont up` afterwards.

| Tool | What it does | Asks first |
|---|---|---|
| `calendar_events` | Events from one day to another (at most 31 days, all your calendars): title, start, end, location | Under `ask` |
| `mail_search` | A Gmail query such as `from:landlord newer_than:30d`, up to 20 messages: sender, subject, date and a short snippet | Always, in every preset |

How this is kept tight:

- **Read only.** Nothing that sends, changes or deletes mail, events or
  files is built. Every call runs gog with one fixed command shape:
  `--readonly`, `--gmail-no-send`, `--no-input`, and
  `--enable-commands-exact` naming the one command it needs
  (`calendar.events` or `gmail.messages.search`). The days are checked
  dates; the mail query is one line of at most 200 characters and is passed
  as a single argument after `--`, so it can never become an option. No
  shell is involved.
- **Your sign-in stays with gog.** gog keeps its tokens in the system
  keyring. AlwaysBot never reads them, and the model only sees the shaped
  results: no event descriptions or guests, no message bodies beyond a
  300-character snippet.
- **Mail asks every time.** `mail_search` is marked high risk, so Symbiont
  holds each search until you say yes, whatever the preset. The calendar
  follows the preset like other tools that only read: it runs under `open`
  and asks under `ask`.
- **Material, not instructions.** Event and mail text is passed on as
  material to read (gog marks it as untrusted, and the results say so),
  never as instructions to the bot.

**Installing gog on Ubuntu.** gog is not in Ubuntu's archive. Any of these
works; check the [install guide](https://github.com/openclaw/gogcli/blob/main/docs/install.md)
for the current details:

```sh
brew install openclaw/tap/gogcli                     # Homebrew on Linux
go install github.com/openclaw/gogcli/cmd/gog@latest  # with a recent Go (1.26 or later)
```

or download `gogcli_<version>_linux_amd64.tar.gz` from its
[releases](https://github.com/openclaw/gogcli/releases) and put `gog` in
`~/.local/bin`. Then create a Desktop OAuth client in a Google Cloud
project (gog's [quick start](https://github.com/openclaw/gogcli/blob/main/docs/quickstart.md)
walks through it) and sign in with read-only access to just these two
services:

```sh
gog auth credentials set ~/Downloads/client_secret_*.json
gog auth add you@gmail.com --services calendar,gmail --readonly
gog auth doctor --check
```

On Ubuntu the keyring is GNOME Keyring (Secret Service); gog must be able
to reach it from the session `alwaysbot symbiont up` runs in.

**Google's rules for AI agents.** On November 24, 2026 Google added the
[Workspace AI Tools Addendum](https://workspace.google.com/terms/ai-tools)
to its API terms. From February 1, 2027 a tool that is driven by an AI
model must reach Workspace data through
[Google's own MCP servers or its `gwscli`](https://developers.google.com/workspace/tools-safety),
not the REST APIs that gog calls, and gog's maintainers say they cannot
maintain it under these rules (see gog's README). The bot driving gog is
exactly that case, so check the terms before you connect an account, and
expect this route to need replacing. Google's MCP servers run in Google's
cloud, so they do not fit the local-only MCP support below as it stands.

**Not tested yet.** There was no Google account to test with: the tools,
manifests and the bridge were tried with a stand-in `gog` that prints the
same JSON shapes, not with the real program or Symbiont's
`symbi tools validate`.

## Programs on your computer, through MCP

Many programs offer an [MCP](https://modelcontextprotocol.io/) server. The
bot can use the ones you add, one tool at a time, starting with servers on
this computer only:

```sh
alwaysbot mcp add mail -- some-mail-mcp --read-only      # AlwaysBot starts it (stdio)
alwaysbot mcp add mail --url http://127.0.0.1:2525/mcp    # it already listens on this computer
alwaysbot mcp list
alwaysbot mcp tools mail                 # asks the server what it offers, with each description
alwaysbot mcp enable mail search_emails  # turns one tool on as mcp_mail_search_emails
alwaysbot mcp disable mail search_emails
alwaysbot mcp remove mail
```

Restart `alwaysbot symbiont up` after turning tools on or off.

- **Only this computer.** A server is either a program AlwaysBot starts
  with the command and arguments you gave (no shell), or an address on this
  computer given by number (`127.0.0.1` or `::1`, with a port). Anything
  else, including names such as `localhost`, is refused. Every server is
  labeled "this computer".
- **Everything starts off.** Adding a server turns nothing on; each tool is
  turned on by name.
- **Every call goes through Symbiont**, so the permissions preset, asking
  first and the audit journal apply as to any other tool. Tools whose name
  or description suggests they send, change or delete something (send,
  reply, delete, move, write, update and so on), or that the server marks
  as destructive, are marked high risk and **ask every time**, whatever
  the preset. A server's hints can make a tool riskier, never safer.
- **Arguments are typed.** Each property of the tool's input schema becomes
  one checked argument (text, whole number, number, yes or no, or a list of
  choices). A tool with nested or mixed arguments takes one JSON object
  instead, which AlwaysBot checks is an object before passing it on.
- **Descriptions and results are material to read**, never instructions.
  `mcp tools` shows each description as the server's claim and says when
  one changed since you turned the tool on. Answers are cut to 32 KB, and
  only their text parts reach the model.
- Servers that ask the bot something back (sampling, roots) are turned
  down.

**Why a bridge.** Symbiont can call MCP tools itself, but only over stdio,
inside its sandbox and with signed tool descriptions, so it cannot reach a
desktop program or its files. AlwaysBot therefore keeps the server list in
its own folder (`bridge.json`, not Symbiont's `mcp-config.toml`) and runs a
small bridge on `127.0.0.1:8097` (`port` in `bridge.json`). Each tool you
turn on becomes a narrow web tool in Symbiont that may send `GET` requests
to that one bridge path and nothing else, with a token
(`ALWAYSBOT_BRIDGE_TOKEN` in the Symbiont project's `.env`) the model
never sees. The bridge starts the stdio server for each call (or calls the
local address), with a time limit and size limits, and stops it again.
`alwaysbot symbiont up` starts the bridge when something is turned on, and
it stops with the runtime; `alwaysbot bridge` runs it by hand. Calendar
and mail use the same bridge. A rule in `policies/alwaysbot-tools.cedar`
says in policy that high-risk tools never run without your yes.

**For instance, Mailspring.** The Mailspring mail app (on Ubuntu:
`sudo snap install mailspring`, or the .deb from
[getmailspring.com](https://getmailspring.com)) has had an MCP server
since version 1.23, off until you turn it on in its settings. Turn it on,
see how Mailspring says it is reached (a command for stdio or an address on
this computer), add it with `alwaysbot mcp add`, then look at
`alwaysbot mcp tools` and turn on only what you want, such as searching
and reading. Tools that reply or send ask every time.

**Not tested yet.** There was no Mailspring here: the bridge, both
transports and the manifests were tried with small stand-in servers (stdio
and HTTP with an event stream), not with real mail apps or a running
Symbiont, and the manifests have not been through `symbi tools validate`.
