# Home Assistant

"Lights off." "Set the heat to 68." "Is the garage door shut?" AlwaysBot
talks to [Home Assistant](https://www.home-assistant.io/) on your own
network, and the everyday commands work without any model.

> This has been tested against a stand-in for Home Assistant, not yet with
> real devices. Start with a lamp.

## Connect it

1. In Home Assistant, open your profile (your name, bottom left), then
   **Security**, and create a **long-lived access token**. Use an
   administrator account for the rooms to show up; with any other account
   the devices are listed without rooms.
2. In AlwaysBot, open **Settings**, then **Home**. Fill in the address, such
   as `http://homeassistant.local:8123`, paste the token and pick
   **Connect**.
3. Pick what the bot may do with each device: **Off**, **See** or **Use**.
   Everything starts off.

Or in a terminal:

```sh
alwaysbot home connect http://homeassistant.local:8123   # asks for the token
alwaysbot home list --all                    # every device, by room
alwaysbot home use light.desk climate.hall   # the bot may use these
alwaysbot home use lock.front_door --ask     # and asks before every use
alwaysbot home see sensor.office_temperature # only look
alwaysbot home drop light.desk               # off again
alwaysbot home try lights off                # try a command
alwaysbot home forget                        # disconnect
```

If the name isn't found, use the number: `http://192.168.1.20:8123`.

## What you can say

By voice or typing, in the desktop app, `alwaysbot chat` and the terminal
face:

- "Lights off", "turn on the office lights"
- "Set the desk lamp to 40 percent", "set the heat to 68"
- "Lock the front door", "close the garage"
- "Is the garage open?", "which lights are on?", "how warm is it in the
  office?"

"Lights off" means the lights you picked under **Use**. When a name fits
more than one device, the bot asks which one. Anything it does not
recognize goes to the brain as usual.

## What asks first

These ask every time, whoever asked for them:

- unlocking, and opening doors, garage doors, gates and windows
- turning an alarm off
- opening a water or gas valve
- switches, buttons and scripts whose name says they work a door, gate,
  lock or alarm
- any device where you ticked **Ask me before every use**

The answer counts for that one time, for a minute; there is no "always".
Locking, closing and arming just happen.

A spoken yes counts, and the bot cannot tell voices apart. If someone at
your window could say it, leave the door on **Off** or **See**.

## With the Symbiont brain

The commands above are fixed phrases. With the
[Symbiont brain](brains.md#symbiont), the bot can also work out what you
mean, through three tools that `alwaysbot symbiont up` keeps in step with
the devices you picked:

| Tool | What it does | Asks |
|---|---|---|
| `home_see` | Says how the devices are | No |
| `home_do` | Lights, heat, closing, locking | No |
| `home_confirm` | Everything under "What asks first" | Every time |

The model gives a device's name and one of a few actions, and AlwaysBot
checks both. It never sees the token, the address or a device you left off.
Restart Symbiont after picking other devices. [Permissions](permissions.md)
apply on top: under `ask`, all three ask.

## The pet reacts

Under **The pet reacts** in the same settings page, or with
`alwaysbot home react`:

- **A cold room:** pick a thermometer and a temperature. Below it the pet
  shivers now and then.
- **The doorbell:** the pet perks up and says "Someone's at the door."
  During do-not-disturb, a call or while muted it only leaves a line in the
  chat.
- **The laundry:** pick the washer's status, or the power its smart plug
  measures. The pet brings an envelope when it is done.

Only what you pick is watched: the doorbell every 3 seconds, the rest once
a minute.

## Through Home Assistant's MCP server

Home Assistant also has its own
[MCP server](https://www.home-assistant.io/integrations/mcp_server/). It
reaches what you expose to voice assistants there, and suits you if you
already keep that list. Add the integration in Home Assistant, then:

```sh
alwaysbot mcp key HOME_ASSISTANT_TOKEN       # skip this if you connected above
alwaysbot mcp add house --home-network \
  --url http://homeassistant.local:8123/api/mcp/assist \
  --header 'Authorization: Bearer ${HOME_ASSISTANT_TOKEN}'
alwaysbot mcp tools house
alwaysbot mcp enable house GetLiveContext
```

Its tools for using devices ask before every call. To only look, set the
integration to read only in Home Assistant. Signing in through the browser
(OAuth) is not supported; use the token.

## What stays private

- AlwaysBot connects straight to the address you gave, on your home network
  only. An address on the internet is refused, also when a name at home
  starts pointing to one. For the same reason a Nabu Casa address does not
  work.
- The token is kept in `keys.env` in AlwaysBot's folder, readable only by
  you. It is a full sign-in to Home Assistant, so delete it there when you
  stop using it.
- With an `http://` address the token crosses your network unencrypted, as
  Home Assistant's own app does there. Use `https://` if you have set up a
  certificate your computer trusts.
- Fixed phrases never reach a model. When a brain in the cloud uses the
  tools, it sees the names and states of the devices you picked.
- The devices you picked are in `home.json`; [backups](backup.md) include
  it, and the token only with `--include-secrets`. Everything the bot does
  at home is in the [activity log](activity.md).

## When it doesn't work

- **"refused the access token":** make a new token and connect again.
- **"turned this computer away (403)":** Home Assistant bans an address
  after several wrong tokens if you set it to. Remove the ban in its
  `ip_bans.yaml` and restart it.
- **"can't reach ... right now":** Home Assistant has lost the device; check
  it there.
