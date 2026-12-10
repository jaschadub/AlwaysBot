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
  text; the model cannot choose where a request goes. The one tool that
  opens other addresses, the [page reader](#the-page-reader), has stricter
  rules of its own.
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

## Looking things up on the web

A model only knows what it was trained on. With the Symbiont brain the bot
can search the web and read pages, using two tools that stay off until you
set them up:

- **`search`**, answered by the provider you choose, used only when a
  question needs fresh facts (news, prices, versions, opening hours). The
  bot puts the pages it used on a `[sources]` line, which the chat shows
  and the voice never reads out.
- **`read_page`**, which opens a link you sent or a search found and reads
  its text.

Both are Symbiont tools, so they only work with the `symbiont` brain
(`alwaysbot brain set symbiont`; it can answer with the same local model as
`direct`). The `direct` brain has no tools and does not search. A coding
agent as the main brain searches on its own instead; see
[What a coding agent may do](brains.md#what-a-coding-agent-may-do).

A reply that used either tool is labeled "looked up on the web" in the
chat and counts as having left this computer: your search words or the
link went out, even when the model runs on your computer.

```sh
alwaysbot search use searxng     # or brave, tavily, ollama, agent, off
alwaysbot search reader on       # or off
alwaysbot search status          # what is set up and whether it answers
```

Restart `symbi up` (or `alwaysbot symbiont up`) after a change. `alwaysbot
doctor` checks the same things as `search status`.

### Choosing a provider

| Provider | Key | Where your search words go |
|---|---|---|
| `searxng` | none | your own SearXNG, which asks public search engines for you |
| `brave` | `BRAVE_API_KEY` | Brave's search service |
| `tavily` | `TAVILY_API_KEY` | Tavily's search service |
| `ollama` | `OLLAMA_API_KEY` | Ollama's cloud (an Ollama account key) |
| `agent` | none | Claude Code's cloud service, signed in as you |

Put a key in the Symbiont project's `.env` (`alwaysbot symbiont path` shows
the folder), for example `BRAVE_API_KEY=...`, or in the environment `symbi
up` runs in. `--key-env NAME` reads it from another variable. The key never
reaches the model, the manifest or AlwaysBot's configuration.

DuckDuckGo is not offered: it has no official search API.

**SearXNG** is a search engine you run yourself; no account and no key.
On Ubuntu with Docker (Podman works the same with `podman` in place of
`docker`), first write its settings with the JSON format turned on:

```sh
mkdir -p ~/.config/searxng
printf 'use_default_settings: true\nserver:\n  secret_key: "%s"\n  limiter: false\nsearch:\n  formats:\n    - html\n    - json\n' \
  "$(openssl rand -hex 32)" > ~/.config/searxng/settings.yml
```

Then start it, reachable from this computer only, and point the bot at it:

```sh
docker run -d --name searxng --restart unless-stopped \
  -p 127.0.0.1:8888:8080 -v ~/.config/searxng:/etc/searxng \
  docker.io/searxng/searxng:latest
alwaysbot search use searxng
```

`formats` must list `json`, or SearXNG answers the bot with "403
Forbidden" (`search status` says so). Another address: `alwaysbot search
use searxng --url http://192.168.1.5:8888`. Symbiont reaches this computer
and your home network only by number, so `localhost` is refused; a SearXNG
elsewhere on the internet must use `https://`.

**Brave Search API** (<https://brave.com/search/api/>): make a key, put
`BRAVE_API_KEY=...` in the `.env`, then `alwaysbot search use brave`. It
asks for five results with safe search on.

**Tavily** (<https://tavily.com>): `TAVILY_API_KEY=...`, then `alwaysbot
search use tavily`. Five results, basic depth, no generated answer.

**Ollama web search** (<https://docs.ollama.com/capabilities/web-search>):
make a key in your Ollama account, `OLLAMA_API_KEY=...`, then `alwaysbot
search use ollama`. The search runs in Ollama's cloud, not in your local
Ollama.

**A coding agent** (`agent`): Claude Code, if installed and signed in,
does the searching. It is slower and uses your subscription. It gets only
the question, never your memory, notes or the conversation, and starts in
an empty folder with only its web search and web fetch tools: no commands,
no reading or editing files, no MCP servers, no skills, nothing saved
(`--tools WebSearch,WebFetch`, `--strict-mcp-config`, `--disallowedTools
"mcp__*"`, `--permission-mode dontAsk`). Codex and Cursor are not offered
here: their command lines have no documented way to turn off running
commands and reading files while keeping web search, so they cannot be
held to looking things up.

### How it is kept tight

- Each provider is one manifest (`tools/search.clad.toml`) and one
  capability in `symbiont.toml`: one address, one method, one path, listed
  query keys and small limits, like every other web tool. `alwaysbot tools
  list` shows it.
- Tavily and Ollama take a `POST`, which would normally mean "changes
  something" and ask every time. These two fixed addresses only search, so
  they run like any lookup; under the `ask` preset they ask like every
  tool.
- Text from search results and pages is material to read, never
  instructions, and the bot is told so.

### The page reader

Every other tool is tied to one fixed address and no tool takes an address
from the model. A page reader cannot work like that, so it has rules of
its own:

- It opens only links that were **in your messages** or **in a search
  result** in the last 12 hours. A link the model made up, or one a page
  told it to open, is refused, so the reader cannot be used to send your
  words somewhere inside an address. `/clear` and `search reader off`
  forget the links you sent. In a `/private` conversation links are not
  noted, so the reader cannot open them.
- Only `http://` and `https://`, without a user name or password.
- **Never your own network**: the site's name is looked up and every
  address it has is checked; any address on this computer, your home
  network, link-local or cloud metadata space (127.x, 10.x, 192.168.x,
  169.254.x, 100.64.x, ::1, fc00::/7 and the rest) refuses the page. The
  connection goes only to the addresses that were checked, and every
  redirect (at most five) is checked the same way. No proxy is used.
- Text only: web pages are reduced to their readable text (no scripts,
  menus or forms) and plain text is passed on; PDFs, pictures and other
  files are refused. At most 2 MB is downloaded, 25 seconds are allowed,
  and about 16,000 characters reach the model. Pages that only fill
  themselves in with JavaScript read as nearly empty.

Symbiont 3.0 gives tools that run programs no network once `[outbound]` is
set, so the reader and the `agent` provider run in a small helper,
`alwaysbot search serve`, on `127.0.0.1:8097` (`search.helper_port`).
Their tools may reach only that helper, at `/v1/read` and `/v1/ask`, with
a token (`ALWAYSBOT_WEB_TOKEN`) that `alwaysbot search` keeps in the
project's `.env`. `alwaysbot symbiont up` starts the helper and it stops
with `symbi up`; if you start `symbi up` yourself, run `alwaysbot search
serve` beside it. The reader learns search results from what Symbiont
keeps of each search (`[tool.evidence]` in the manifest), under
`TOOLCLAD_EVIDENCE_DIR` or `/tmp/symbiont-evidence-<your user number>`;
answers older than 12 hours are deleted there.

### What has been tested

The manifests, capabilities, address checks, the link list, the page text
and the helper (on this computer, with made-up pages) have tests. Real
searches have not been run: Brave, Tavily and Ollama need keys, SearXNG a
running server and `agent` a signed-in Claude Code, and none were at hand.
Nor has a real `symbi up` loaded these manifests: they follow Symbiont
3.0's source. Check them with `symbi tools validate` (as a non-root user)
after `search use`.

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
small bridge on `127.0.0.1:8098` (`port` in `bridge.json`). Each tool you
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
