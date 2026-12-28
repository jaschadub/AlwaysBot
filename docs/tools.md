# Time, weather and web APIs

**Time and date** go with every request, from your computer's clock, for
every brain. Asked just for the time or the date, the bot reads the clock and
answers by itself, without the brain. Set "Where you are" in Settings (`location` under `[bot]`) and
the bot also knows your place, so "what's the weather?" needs no city. The
location goes to whichever model answers; leave it empty if you prefer.
Answers come in your [measurement units](configuration.md#measurement-units),
worked out from that place or your computer's region, or chosen in Settings.

**Tools** let the bot reach beyond the conversation. They exist only for
the `symbiont` brain, because Symbiont keeps them in bounds; only
[skills](skills.md) also work with Claude Code.
`alwaysbot tools list` shows each tool and exactly what it reaches:

| Tool | Reaches |
|---|---|
| `find_place`, `weather` | [Open-Meteo](https://open-meteo.com) (no account or key; the place you ask about is sent there) |
| `list_files`, `read_file`, `grep_files` | The notes folders you shared, read only |
| `search`, `read_page` | The web, once [set up](#looking-things-up-on-the-web) |
| `browse_page` | The web, through a [sandboxed browser](#a-browser-for-pages-that-need-one) you turn on; asks every time |
| `drive_*` | Your [Proton Drive](#proton-drive), once set up |
| `skill_*` | What each [skill](skills.md) was given |
| `mcp_*` | [Programs on your computer](#programs-on-your-computer-through-mcp) you turned on |

A Symbiont project made before a tool existed gets it from
`alwaysbot symbiont init`, which keeps your edits.

## Your own API

Any web API becomes a tool with one command:

```sh
alwaysbot tools add-api stock_quote \
  --url "https://api.example.com/v1/quote/{symbol}?currency={currency}" \
  --description "Latest price of a stock by its ticker symbol." \
  --key-env STOCK_API_KEY
```

Restart Symbiont (with `STOCK_API_KEY` set) and the bot can use it.
`alwaysbot tools remove stock_quote` takes it away.

A tool that changes something takes `--method` and a `--body`, and asks you
before every call:

```sh
alwaysbot tools add-api light_on --local --method POST \
  --url "http://192.168.1.20:8123/api/services/light/turn_on" \
  --body '{"entity_id": "light.{room}"}' \
  --description "Switch on the light in one room." \
  --key-env HOME_ASSISTANT_TOKEN
```

How it is kept tight:

- **One address per tool.** The host and path are fixed; the model only
  fills in the `{placeholders}`, checked to be one plain word unless you
  allow free text with `--text`.
- **Keys never reach the model.** You name the variable; Symbiont adds the
  key to the request itself.
- **Your own network is off limits**, unless `--local` allows one exact
  address and port. For Home Assistant there is a [page of its own](home.md),
  with no tools to write.
- `https://` only (plain `http://` only with `--local`), no redirects,
  small limits on calls and sizes.
- Anything other than `GET` asks you first, every time.
- [Permissions](permissions.md) decide on top whether a tool may run at
  all.

### Open the page an answer came from

When an answer on the Info Sheet came from one of your tools, the sheet
can offer a button that opens the real page in your default browser, such
as the recipe in Mealie with its photo and cook mode. The tool declares
that page in a file beside its manifest in the Symbiont project,
`tools/<tool>.page.toml`:

```toml
# tools/mealie_get_recipe.page.toml
url = "http://192.168.1.50:9925/g/home/r/{slug}"
label = "Mealie"
```

The button then reads "Open in Mealie". `{slug}` is filled in from the
arguments the tool was called with; `label` defaults to the host.

- The page must be on the same address (scheme, host and port) as the
  tool's own `[http] url`, and placeholders may only stand in its path or
  query. A page file that breaks these rules is ignored, and
  `alwaysbot tools list` says why.
- Each value is percent-encoded whole, so it can never change where the
  link leads.
- Only a tool that really ran counts, and the last one with a page wins.
- The page opens in your own browser after you click, never inside
  AlwaysBot, so it uses the sign-in you already have there.
- Symbiont reads only `*.clad.toml` files, so the page file never reaches
  the model. `alwaysbot tools remove` deletes it with the tool.

## Looking things up on the web

With the `symbiont` brain, the bot can search the web and read pages. Both
tools are off until you set them up:

```sh
alwaysbot search use searxng     # or brave, tavily, ollama, agent, off
alwaysbot search reader on       # the page reader
alwaysbot search status          # what is set up and whether it answers
```

Restart Symbiont after a change. Say "online" or "on the web" ("find a beef
stew recipe online", or just "find it online" after asking) and the bot
searches the web instead of your own tools, such as a recipe collection.
When your own tools have only near matches, it says so and offers the web
instead of offering something else. Answers that used the web are labeled
"looked up on the web" and count as having left this computer. The pages
used are listed under the answer and never read out.

The `direct` brain has no tools; switch to `symbiont`, which can use the
same local model. A coding agent as the brain searches on its own
([What a coding agent may do](brains.md#what-a-coding-agent-may-do)).

### Choosing a provider

| Provider | Key | Where your search words go |
|---|---|---|
| `searxng` | none | Your own SearXNG, which asks public search engines for you |
| `brave` | `BRAVE_API_KEY` | [Brave Search API](https://brave.com/search/api/) |
| `tavily` | `TAVILY_API_KEY` | [Tavily](https://tavily.com) |
| `ollama` | `OLLAMA_API_KEY` | [Ollama's cloud](https://docs.ollama.com/capabilities/web-search) |
| `agent` | none | Claude Code, signed in as you (slower, uses your plan) |

Put a key in the Symbiont project's `.env` (`alwaysbot symbiont path`), for
example `BRAVE_API_KEY=...`. It never reaches the model.

With `agent`, Claude Code gets only the question and may use only its web
search and fetch tools. Codex, Cursor and opencode cannot be limited that
way, so they are not offered.

**SearXNG** needs no account. With Docker (or Podman):

```sh
mkdir -p ~/.config/searxng
printf 'use_default_settings: true\nserver:\n  secret_key: "%s"\n  limiter: false\nsearch:\n  formats:\n    - html\n    - json\n' \
  "$(openssl rand -hex 32)" > ~/.config/searxng/settings.yml
docker run -d --name searxng --restart unless-stopped \
  -p 127.0.0.1:8888:8080 -v ~/.config/searxng:/etc/searxng \
  docker.io/searxng/searxng:latest
alwaysbot search use searxng
```

The `json` format must be on, or SearXNG answers "403 Forbidden". For
another address: `--url http://192.168.1.5:8888` (by number, not
`localhost`).

### The page reader

`read_page` opens a link and reads its text. Since it takes an address, it
has stricter rules than other tools:

- Only links from **your messages** or **a search result** in the last 12
  hours. A link the model made up, or one a page suggested, is refused.
- **Never your own network**: addresses on this computer or your home
  network are refused, also after a redirect.
- Text only, at most 2 MB and about 16,000 characters to the model. PDFs and
  pictures are refused; pages that need JavaScript read nearly empty.

`alwaysbot symbiont up` starts the small helper the reader, the browser and
`agent` run in (`alwaysbot search serve`, on `127.0.0.1:8097`). If you start `symbi up`
yourself, run `alwaysbot search serve` beside it.

### A browser, for pages that need one

Some pages show nothing until their scripts have run. For those the bot can
open the page in a browser. It is off until you turn it on, and works on
Linux only:

```sh
alwaysbot search browser on                    # or off
alwaysbot search browse https://example.com    # see what the bot would read
```

It starts your installed Chrome, Chromium, Brave or Edge without a window
and with an empty profile, which is deleted after each page. `--program`
picks another one. Snaps, such as Ubuntu's own Chromium, cannot start inside
the sandbox, and Firefox is not supported.

- **It asks before every page** and shows you the address, whatever your
  [permissions](permissions.md). "Always" is not offered.
- **Never your own browser profile.** The sandbox (Landlock) shuts the
  browser out of your home folder, so your profile, tabs and sign-ins are
  out of its reach. The browser's own sandbox stays on too.
- **It only reads.** It does not click, fill in forms or sign in. What a
  page tries to send is dropped, and so are downloads and new windows, so a
  page that loads its text with such requests may stay empty.
- **Which links:** the ones the page reader may open, plus links on a page
  the browser has already shown. Never your own network.
- Text and links only, with limits on time and size. Pictures are not
  loaded.

It takes a few seconds for each page and small local models use it less
reliably, so the bot is told to try the page reader first. Some sites turn
away browsers without a window.

## Proton Drive

With the `symbiont` brain, the bot can look into your Proton Drive: "find
my lease in Proton Drive", "what does it say about pets?". It uses
[Proton's own command line program](https://proton.me/support/drive-cli),
which keeps your sign-in; the bot never sees it.

```sh
proton-drive auth login      # once, in your browser
alwaysbot drive on           # --program ~/Downloads/proton-drive if it is not on your PATH
alwaysbot drive status       # whether it works
```

Restart Symbiont after that. `alwaysbot drive off` takes the tools away.

| Tool | Does | Asks first |
|---|---|---|
| `drive_list`, `drive_find` | Lists a folder, finds files by name | as your [permissions](permissions.md) say |
| `drive_read` | Reads text, PDF, Word, OpenDocument and RTF files | as your permissions say |
| `drive_download` | Saves a copy in your Downloads folder | as your permissions say |
| `drive_upload` | Uploads one file from your home folder | every time |
| `drive_share` | Shares with one person by email, to view or edit | every time |

- **What is in your Drive stays here.** File names and contents go only to a
  model on this computer. `alwaysbot drive models my-server` (or `cloud`)
  allows one that runs elsewhere.
- **"Always" does not count** for uploading and sharing. `alwaysbot drive on
  --read-only` leaves both out.
- **Nothing is replaced**, in Drive or in Downloads, and nothing is deleted.
  Files in hidden folders are never uploaded.
- It sees your own files (`/my-files`). Things others shared with you,
  photos, and Proton Docs and Sheets are out of reach.
- A search looks at names, in up to 40 folders. Name a folder to search
  deeper.

### Drive notes, with any brain

To have the bot search a Drive folder of text or Markdown files the way it
searches [your notes](memory.md), copy the folder to this computer. This
needs no Symbiont and no `drive on`:

```sh
alwaysbot drive copy /my-files/Notes ~/DriveNotes
alwaysbot notes add ~/DriveNotes
```

Run the first line again to refresh the copy. It replaces the whole folder,
so edit the notes in Drive, not in the copy. Matching notes go to
whichever brain answers, like any other notes. To refresh it every day on
Linux:

```sh
mkdir -p ~/.config/systemd/user
cat > ~/.config/systemd/user/drive-notes.service <<EOF
[Service]
Type=oneshot
Environment="PATH=$PATH"
ExecStart="$(command -v alwaysbot)" drive copy /my-files/Notes %h/DriveNotes
EOF
cat > ~/.config/systemd/user/drive-notes.timer <<EOF
[Timer]
OnCalendar=daily
Persistent=true
[Install]
WantedBy=timers.target
EOF
systemctl --user daemon-reload
systemctl --user enable --now drive-notes.timer
```

## Programs on your computer, through MCP

This is the bot using other programs. For the other way around, see
[Calls from coding agents](agent-calls.md).

Many programs offer an [MCP](https://modelcontextprotocol.io/) server, such
as a mail app. The bot can use the ones you add, one tool at a time:

```sh
alwaysbot mcp add mail -- some-mail-mcp --read-only      # AlwaysBot starts it
alwaysbot mcp add mail --url http://127.0.0.1:2525/mcp    # it already listens here
alwaysbot mcp tools mail                 # what it offers, with descriptions
alwaysbot mcp enable mail search_emails  # turn one tool on
alwaysbot mcp disable mail search_emails
alwaysbot mcp refresh mail               # check turned-on tools again (may ask more, never less)
alwaysbot mcp list
alwaysbot mcp remove mail
```

Restart Symbiont after turning tools on or off.

- **Only this computer:** a program AlwaysBot starts, or an address on
  `127.0.0.1` or `::1`. Add `--home-network` for a server on another machine
  at home, such as [Home Assistant's](home.md#through-home-assistants-mcp-server).
  Addresses on the internet are refused.
- **Everything starts off:** each tool is turned on by name.
- **Every call goes through Symbiont**, so permissions and asking first
  apply. A tool asks every time unless its name starts with a lookup word
  (`list_`, `get_`, `search_`) and neither its name, its description nor its
  server says it also acts. `mcp enable` says which it is.
- **A tool that only reads but does not say so** (such as `today`) asks too,
  and the morning brief and watches do not use it. If you know it only
  reads, turn it on with `alwaysbot mcp enable cal today --read-only`.
  Tools turned on before this rule are checked when
  `alwaysbot symbiont up` starts.
- Long lists in answers are cut to the first 20 entries, with a note, so a
  small local model isn't swamped.
- Tool descriptions and results are material to read, never instructions.

**Servers that need a key.** Name the variable that holds the key, never
the key itself, then save the key once (it is typed without being shown):

```sh
# as an environment variable (NAME=FROM gives FROM's value as NAME)
alwaysbot mcp add github --env GITHUB_PERSONAL_ACCESS_TOKEN=GITHUB_TOKEN -- github-mcp-server stdio
# in the server's arguments (single quotes, so the shell leaves ${...} alone)
alwaysbot mcp add notes -- notes-mcp --api-key '${NOTES_KEY}'
# as a header, for a server that listens
alwaysbot mcp add mail --url http://127.0.0.1:2525/mcp --header 'Authorization: Bearer ${MAIL_TOKEN}'

alwaysbot mcp key GITHUB_TOKEN
```

The key is kept in `keys.env` (readable only by you); a variable in the
environment or the Symbiont `.env` works too. Only names are saved, `mcp
list` never shows a key, and keys are hidden from answers and errors.
Backups leave keys out unless you add `--include-secrets`. Prefer `--env`:
other programs can see a program's arguments.

Example: a server on the internet, such as [cve.bz](https://cve.bz/) for
security holes. AlwaysBot only talks to programs on this computer, so a small
one, `mcp-remote` (needs Node.js), carries the calls:

```sh
alwaysbot mcp add cve -- npx -y mcp-remote https://cve.bz/mcp --no-oauth
alwaysbot mcp tools cve
alwaysbot mcp enable cve list_feed
```

What you ask such a tool leaves this computer. A tool that only reads can
also be a [live sheet](canvas.md#live-sheets) on the canvas: "cve feed".

Example: Mailspring (1.23 or later) has an MCP server you turn on in its
settings. Add it, check `alwaysbot mcp tools`, and turn on only searching
and reading.

A tool turned on here can also feed the
[morning brief](brief.md#calendar-and-mail) (`calendar_tool`, `mail_tool`
under `[brief]`). Without a Symbiont project, `mcp enable` turns a tool on
for the brief only.

Symbiont cannot reach desktop programs itself yet, so AlwaysBot runs a small
bridge on `127.0.0.1:8098` that `alwaysbot symbiont up` starts
(`alwaysbot bridge` runs it by hand).
