# The canvas

The canvas is a desk for answers worth keeping. A table, a plan or a list
lands on it as a **sheet** you can work with: tick things off, sort a table,
type a note, move it aside, come back to it tomorrow. Your bot stays where it
is on the screen and answers there; tell it what you want next in its chat,
out loud, or in the bar at the bottom of the canvas.

![The canvas with a comparison, this computer's load and today's calendar](images/canvas.png)

It is off until you open it: choose **Canvas** in the tray menu, say "open
the canvas", type `/canvas`, or run `alwaysbot-desktop --canvas` (good for a
key bind). While it is open, long answers land there instead of on the Info
Sheet. Close it and everything is as before; your sheets stay for next time.

The canvas is a window like the Info Sheet: it opens beside the bot and has
no frame. Drag it by its top bar, resize it at the right edge, the bottom or
the corner (double-click the corner for the usual size), and pin it with 📌
to keep it in front. The size is remembered. Esc or ✕ closes it.

## Getting things onto it

| Say or type | What comes up |
|---|---|
| "compare three tents for rainy weather on the canvas" | The answer, written by your brain, as a sheet |
| "put that on the canvas" | The bot's last answer |
| "show my day on the canvas" | Today's and tomorrow's calendar |
| "put this computer on the canvas" | How busy the processor and memory are, live |
| "show my reminders on the canvas" | Reminders; also "watches" and "what you did" |
| "a note called Gifts", "a checklist for the trip" | An empty note or list to fill in |

In the canvas's own bar you can leave out "on the canvas" for all but the
first. By voice and in the other chats, only a message that names the
canvas counts.

Any brain works. It writes Markdown as always, and AlwaysBot turns tables,
`- [ ]` lines, "Name: 42%" lines and values over time into parts you can
use. What it does not recognize stays the text it was.

## Working with sheets

- Drag a sheet by its bar, resize it at the corner, and pin it to keep it in
  front. With the keyboard, move to its title and use the arrow keys, with
  Shift to resize.
- **Tidy** lays the open sheets side by side. Pinned ones stay.
- Roll a sheet up and it waits as a small scroll at the edge.
- "Bring back the last sheet" undoes closing one.
- **Ask about this** sends the sheet, with your ticks and notes, along with
  your next question.
- **Copy** and **Save** (as a note) take your changes with them.
- The canvas holds 12 sheets. In a narrow window they stack.

## Changing how it looks

Say what you want: "darker, with bigger text", "make it cozy", "terminal
style", "make this sheet green". The canvas shows it at once and asks. **Keep
it**, or it changes back by itself after 30 seconds. "Undo" goes back
further, and "reset the look" starts over. **Look** has the same choices as
buttons.

Warnings, permission questions and the microphone's state cannot be hidden
or restyled away, whoever asks.

## From scripts

```sh
alwaysbot canvas put build.md --title "Night build"   # a Markdown file
uptime | alwaysbot canvas put - --title "Server"         # what is piped in
alwaysbot canvas put status.json                      # A2UI messages
alwaysbot canvas check status.json                    # only say if it is fine
alwaysbot canvas list
alwaysbot canvas open
```

Putting a sheet with the same title again replaces it. It works whether or
not the desktop app is running. A program can change and remove only sheets
that programs put there, never yours or the bot's.

JSON is a small, closed part of [A2UI](https://a2ui.org/) 1.0: one message,
or one on each line, of `createSurface`, `updateComponents`,
`updateDataModel` and `deleteSurface`. Unknown parts, web addresses to load,
HTML and scripts are refused, and a refused file changes nothing. There are
examples in `crates/alwaysbot-core/src/canvas/fixtures/`.

## What is kept, and what goes where

- Sheets are saved in `canvas.json` in AlwaysBot's folder, readable only by
  you, and are part of a [backup](backup.md).
- **Your calendar, reminders, watches and the activity log never go to a
  brain.** Those sheets are read on this computer, have no "Ask about this",
  and what they show is not saved in the file.
- A sheet says who wrote it. If its words went to a cloud service it says
  "left this computer".
- Sheets made in a [private conversation](memory.md#private-conversation)
  are marked, never saved, and gone when it ends.
- [Forgetting](memory.md#what-forgetting-removes) something also takes away
  sheets that mention it.

## Not there yet

Sheets cannot approve tools: permission questions stay in the bot's own
chat. The format also takes a few settings the canvas does not draw yet
(`alwaysbot canvas check` names them).
