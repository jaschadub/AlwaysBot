# Your own items for the canvas

Describe a small panel and your bot builds it: "make me a card with my five
newest records and what they're worth". It appears on the
[canvas](canvas.md) with real data, you shape it until it is right, and then
you keep it. From then on it refreshes by itself, without asking your brain.

![A wall of record covers, a price chart and a budget on the canvas](images/canvas-items.png)

## Make one

Type it [anywhere on the canvas](canvas.md#getting-things-onto-it), or say it
or write it in the chat while the canvas is open:

- "make me a wall of my record covers"
- "build a tracker for ~/runs.csv"
- "bitcoin price", "0.25 BTC, 3 ETH and 40 SOL"
- "currency converter", "make a card with dollars in euros and yen"
- "log my water", "track my expenses"
- "kanban board for the garden with To do, Growing and Done"
- "status lights for example.com, nas:22 and ~/Backups"
- "button to turn off the desk lamp"

**+** at the bottom left has a few to start from, and the ones you kept.

Your brain picks where the data comes from and which ready-made pieces show
it. It does not write a program. An item reads and draws, and does nothing
else until you press a button on it, which [asks first](#buttons). A card
that controls your music player is there [ready-made](canvas.md#music). Every
line above but the first two is so common that no brain is asked.

## Shape it

Select the item and type what should change, or say it with the item in
front. By name works anywhere: "sort the records card by value".

| Say | What happens |
|---|---|
| "bigger covers", "smaller pictures" | Pictures in three sizes |
| "sort by value", "reverse the order" | Another order. The five newest stay the five newest |
| "show only ten", "show all" | How many |
| "in euros", "in yen" | Another currency for prices |
| "add solana", "remove bitcoin", "add nas:22" | One more, or one less, on a card of prices or status lights |
| "as a table", "as a wall", "as a pie chart" | Another piece for the same data |
| "as a kanban board", "group by who" | Columns of cards, and what they stand for |
| "tabs by genre", "add a search box" | [Something to find entries with](#find-something) |
| "tell me when groceries goes over 600" | [An alert](#be-told-about-a-limit) |
| "refresh every hour" | How often it is read |

**✎** on the item opens a line beside it with suggestions and the same choices
as buttons. Type anything else there, such as "put the total on top", which
your brain works out. Every change is shown
first: **Keep it** or **Change back**. "Keep it" and "undo" work in words too,
for a minute.

## The pieces

| Piece | Good for |
|---|---|
| Wall of pictures | Covers, posters, photos. Click one to open it |
| Cards | A picture, a name, a value, how it changed and a small line |
| Table, bars, pie | Anything with names and numbers |
| Line over time | A price or a measurement, with one day to one year to pick |
| Number, dial | A total, or how far along a goal is |
| Budget | Spent against a limit, and what is left or over |
| Currency converter | Type an amount and pick two currencies |
| Timeline, countdown, calendar | What happened, what is coming, and how often |
| Facts, quote | One record's details, or a text |
| Quick log | Water, workouts, expenses: tap a button or type it |
| Kanban board | Cards in columns, such as To do, Doing and Done |
| Status lights | Whether sites, servers and backups are fine |
| Button | Something you do often, such as one light or one command |

### Quick log

"Log my water" makes a card with buttons to tap, a box to type anything else
("taxi 12.50"), what today adds up to, and **Undo** for the newest entry.

Each log is a CSV file in `lists/` in AlwaysBot's folder, so a spreadsheet can
open it. Other items can read the same list: "a pie chart of my expenses".

### Kanban board

![A kanban board of a task file, next to a card with two sources](images/canvas-kanban.png)

"Make me a kanban board" starts an empty one, on the canvas or in the
chat, also while the canvas is closed. "Kanban board for the garden with To do,
Growing and Done" names it and its columns.
Type a card under a column and drag it along. With a card selected, the arrow
keys move it and **Delete** takes it off. It is kept in `lists/` too.

Any other item can be shown that way: "as a kanban board" makes a column of
each status, or of whatever you say ("group by who"). There, moving a card
moves it on this sheet only. The file or service it came from stays as it
is, and the sheet says so.

### Status lights

Each light is a web address, a server and port (`nas:22`), a device that
answers a ping (`192.168.0.1`), or a file or folder
on this computer that should have changed within a time, such as a backup. The
data of any other item with a state in it can be shown as lights too.

Lights look while the canvas is open. To be told when something goes down, say
"monitor 192.168.0.1": that [goes on with the canvas
closed](watches.md#a-device-a-server-or-a-site).

### Buttons

A button switches one of the [Home Assistant devices you
picked](home.md), runs one command of a [skill](skills.md) (Linux
only), or uses one [tool you turned on](tools.md). Under it stands what it
really does, whatever its name says.

**Pressing it asks in the bot's chat first**, with the whole command. A yes
counts once. Devices you picked for use also offer **Always**, for that button's
device and action; locks and other things that always need a yes do not. The
answers are under Settings, and with permissions locked no button runs.

### Find something

Tabs and a search box go over the other pieces, which then show only what
fits. What you picked is not saved.

### Two sources on one card

A card can hold a second source, for example what you spent beside what is
coming up in your calendar. Ask for both in one sentence. Each source is asked
about on its own.

## Be told about a limit

"Tell me when bitcoin drops below 80,000" works in the chat and on the canvas,
and for any number an item shows: "tell me when groceries goes over 600". The
bot brings an envelope when the number passes the limit, **also while the
canvas is closed**. On the card the value is marked "past your limit", and **✎**
lists the limits, each with **Stop**.

These are [watches](watches.md), with the same rules for staying quiet.

## Where the data comes from

| Source | What is read | Read again every |
|---|---|---|
| A [skill](skills.md) of your bot | What one of its commands that only look something up prints. Linux only | 30 minutes |
| A [tool you turned on](tools.md#programs-on-your-computer-through-mcp) | Its answer, if it only reads | 15 minutes |
| A file | CSV or JSON on this computer | 5 minutes |
| A web address | JSON or CSV at one public https address | 30 minutes |
| Cryptocurrency prices | [Kraken](https://www.kraken.com/)'s public prices, no account | 5 minutes |
| Your own lists | Logs and kanban boards you made here | At once |
| Your calendar | The next five days, from the [calendar of your morning brief](brief.md) | 15 minutes |
| Checks | Whether sites, servers and files are fine | 5 minutes |
| Exchange rates | Central banks' reference rates from [Frankfurter](https://frankfurter.dev/), no account | 3 hours |

**The item asks before it reads a new source**, and shows exactly what it
would read. Your yes covers that skill, tool, file or address from then on.

There are no stock prices built in: AlwaysBot knows no dependable source that
works without an account. Use a file your bank or broker exports, or a tool
you connect. Prices are for information. AlwaysBot does not trade or advise.

Items are read only while the canvas is open and they are not rolled up. Only
a number you asked to be told about is looked at with the canvas closed.

## Share it

**✎ › Save as a file** writes the item to your Downloads folder. How much you
hold of a coin is left out, and so is the name of your home folder; a skill's
command, a tool's arguments or an address are in it, so look at the file
before you hand it on. **▾ › An item from a file…** puts one from somebody
else on your canvas. It reads nothing until you allow it, and a button on it
asks like any other, with what it really does. Your logs, your boards' cards
and your alerts are never in the file.

In a terminal:

```sh
alwaysbot canvas items list
alwaysbot canvas items show "Crypto watchlist"
alwaysbot canvas items export "My newest records" > records.item.json
alwaysbot canvas items add records.item.json
alwaysbot canvas items remove "My newest records"
```

## What goes where

- To design or change an item, your brain gets your words, what your skills
  and tools are for, the instructions of the skill it picks, and the names of
  the fields in the data. It never gets the data.
- Kraken hears which coins you look at, never how much you hold: that is
  worked out on this computer. Frankfurter hears which currencies.
- What a skill, a tool or a file says stays on this computer. Such items, and
  ones with what you hold, have no "Ask about this".
- Your lists, your calendar and what a check says never go to a brain.
- A number you are told about is read by the desktop app itself, and no model
  is asked.
- Pictures load by the same rules as [pictures in the
  chat](desktop.md#pictures-in-the-chat): a site that is not on your list waits for a click.
- Kept items are files in `items/` in AlwaysBot's folder, and your lists are in
  `lists/`. Both are readable only by you, and part of a [backup](backup.md). What they show is not saved. On a
  new computer they ask again before they read.
