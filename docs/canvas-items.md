# Your own items for the canvas

Describe a small panel and your bot builds it: "make me a card with my five
newest records and what they're worth". It appears on the
[canvas](canvas.md) with real data, you shape it until it is right, and then
you keep it. From then on it refreshes by itself, without asking your brain.

![A wall of record covers, a price chart and a budget on the canvas](images/canvas-items.png)

## Make one

Type it in the box on the canvas, or say it or write it in the chat while
the canvas is open:

- "make me a wall of my record covers"
- "build a tracker for ~/runs.csv"
- "bitcoin price", "0.25 BTC, 3 ETH and 40 SOL"
- "currency converter", "make a card with dollars in euros and yen"

**▾** beside the box has a few to start from, and the ones you kept.

Your brain picks where the data comes from and which ready-made pieces show
it. It does not write a program, so an item can do no more than read and
draw: it cannot control lights or another app. A card that controls your music
player is there [ready-made](canvas.md#music). The last three lines above are so common that no brain is asked.

## Shape it

With the item in front, say or type what should change:

| Say | What happens |
|---|---|
| "bigger covers", "smaller pictures" | Pictures in three sizes |
| "sort by value", "reverse the order" | Another order. The five newest stay the five newest |
| "show only ten", "show all" | How many |
| "as a table", "as a wall", "as a pie chart" | Another piece for the same data |
| "refresh every hour" | How often it is read |

**✎** on the item has the same as buttons, and a box for anything else, such
as "put the total on top", which your brain works out. Every change is shown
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

## Where the data comes from

| Source | What is read | Read again every |
|---|---|---|
| A [skill](skills.md) of your bot | What one of its commands that only look something up prints. Linux only | 30 minutes |
| A [tool you turned on](tools.md#programs-on-your-computer-through-mcp) | Its answer, if it only reads | 15 minutes |
| A file | CSV or JSON on this computer | 5 minutes |
| A web address | JSON or CSV at one public https address | 30 minutes |
| Cryptocurrency prices | [Kraken](https://www.kraken.com/)'s public prices, no account | 5 minutes |
| Exchange rates | Central banks' reference rates from [Frankfurter](https://frankfurter.dev/), no account | 3 hours |

**The item asks before it reads a new source**, and shows exactly what it
would read. Your yes covers that skill, tool, file or address from then on.

There are no stock prices built in: AlwaysBot knows no dependable source that
works without an account. Use a file your bank or broker exports, or a tool
you connect. Prices are for information. AlwaysBot does not trade or advise.

Items are read only while the canvas is open and they are not rolled up.

## Share it

**✎ › Save as a file** writes the item to your Downloads folder. How much you
hold of a coin is left out, and so is the name of your home folder; a skill's
command, a tool's arguments or an address are in it, so look at the file
before you hand it on. **▾ › An item from a file…** puts one from somebody
else on your canvas. It cannot run anything of its own, and it reads nothing
until you allow it.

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
- Pictures load by the same rules as [pictures in the
  chat](desktop.md#pictures-in-the-chat): a site that is not on your list waits for a click.
- Kept items are files in `items/` in AlwaysBot's folder, readable only by
  you, and part of a [backup](backup.md). What they show is not saved. On a
  new computer they ask again before they read.
