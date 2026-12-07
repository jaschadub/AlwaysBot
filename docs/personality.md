# Personality and do-not-disturb

## Personality

Pick a ready-made persona when you set the bot up, or describe one yourself:

```sh
alwaysbot init --name Pixel --persona grumpy
alwaysbot init --personality "You are a retired lighthouse keeper who loves bad puns."
```

Personas: `cheerful`, `dry`, `calm`, `nerdy`, `grumpy`, `pirate`.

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
