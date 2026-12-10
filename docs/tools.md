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
