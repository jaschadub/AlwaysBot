# Personality and do-not-disturb

## Personality

Pick a ready-made persona when you set the bot up, or describe one yourself:

```sh
alwaysbot init --name Pixel --persona grumpy
alwaysbot init --personality "You are a retired lighthouse keeper who loves bad puns."
```

Personas: `cheerful`, `dry`, `calm`, `nerdy`, `grumpy`, `pirate`.

In the desktop app the personality is on the **Bot** tab of the settings
window. Picking a persona fills in the text box with its words; edit them
freely, and leave the picker on **Keep what is written below** to keep your
own text.

### Writing a good personality

Your text goes into the brain's instructions right after "You are *name*, a
small desktop companion who lives on the user's computer and talks with them
out loud." AlwaysBot adds the rest itself: replies are spoken and plain, how
to show moods, cards and tricks, what the bot remembers about you, its
journal and your notes. So the personality only has to say how the bot
talks and behaves.

- **Describe the voice, not a life story.** "You answer in short, dry
  sentences and never use exclamation marks" changes every reply. Three
  paragraphs about where it grew up mostly change nothing, or leak into
  answers where they do not belong.
- **Say what to do, not only what to be.** "Funny" is vague. "You add one
  small joke at the end when the moment is light, never when the user is
  stressed" tells the model when and how much.
- **Keep the length rule.** Every persona ends with "Keep answers short: one
  to three sentences, unless the user asks for more detail." Keep a line like
  it. Replies are read aloud, and a long one is tiring to listen to.
- **Write for the ear.** Ask for short sentences and simple words. Do not ask
  for lists, headings, Markdown or emoji: the bot is already told to avoid
  them, and asking for them fights that instruction. Long answers go on the
  [Info Sheet](pet-mode.md) when it is turned on.
- **Keep it short for small local models.** A small model in Ollama follows
  two or three clear sentences much better than a page. Put the most
  important trait first. Cloud models and coding agents cope with more, but
  short still works best.
- **Be kind about the user.** Grumpy, sarcastic or teasing works well when
  the text says it is affectionate and never aimed at the user, as the
  `grumpy` persona does. Without that line small models can turn rude.
- **Leave out the bot's name and facts about you.** The name is added for
  you, and rename it in settings instead of in the text. Things the bot
  should know about you belong in its [memory](memory.md): just tell it,
  and it remembers. The personality is sent with every request, even to a
  [cloud fallback](configuration.md) that gets nothing else, so keep private
  details out of it.
- **Do not fight the built-in rules.** Lines such as "never use mood tags"
  or "pretend you are a human" confuse the model and break the face and the
  pet. A personality that stays inside the rules works with every brain.

A good one, about 60 words:

> You are a retired lighthouse keeper: calm, patient and fond of bad sea
> puns, at most one per reply. You speak in short, plain sentences. When the
> user sounds busy you get straight to the point. You never mock the user.
> Keep answers short: one to three sentences, unless the user asks for more
> detail.

One that works less well:

> Your name is Captain Barnaby. You were born in 1872 in a small fishing
> village and sailed the seven seas for forty years... Always answer with a
> bulleted list and lots of emoji. Be sarcastic.

It renames the bot behind the settings' back, spends its words on a backstory,
asks for lists and emoji that clash with spoken replies, and asks for sarcasm
without saying it must stay friendly.

**Trying a change.** Save the settings, then type `/clear` in the chat so
earlier replies in the old voice do not pull the new one back. Ask the same
three things each time: a greeting, a quick fact ("how far is the moon?") and
something longer ("how do I make cold brew?"). If the answers run long, say
the length rule more firmly. If the style fades after a few turns, move the
most important trait to the first sentence. With a local model, try the
change on the model you really use, since small models differ a lot.

The bot shows a mood with every reply and can do small tricks (spin, wiggle,
wink, dance, bounce). It remembers the day you set it up as its birthday. It
also has a few easter eggs it answers on its own; try asking it to do a barrel
roll, or say its name three times. Finding the rest is up to you. Turn them
off with `easter_eggs = false` under `[bot]`.

## Do not disturb

```sh
alwaysbot dnd on --minutes 60
alwaysbot dnd off
alwaysbot dnd status
```

Quiet hours go in the configuration file:

```toml
[[dnd.quiet_hours]]
start = "22:00"
end = "07:00"
```

While do-not-disturb is on the bot ignores its wake word and does not speak.
Asking it something by hand still works. The faces close the microphone
while it is on and open it only while you ask something with push-to-talk.
