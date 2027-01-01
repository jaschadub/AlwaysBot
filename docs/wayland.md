# Wayland and Hyprland

Wayland gives the desktop, not the app, the say over two things the face
would like to do itself. The face tells you so in its chat and its settings
instead of failing quietly, and here is what to do about each.

**Staying on top.** The window asks to float (it has a fixed size, which
tiling desktops take as the cue), but whether it stays above other windows,
on every workspace, without blur or a border, is for the desktop to decide.
On Hyprland with a `hyprland.lua` (the only kind it reads from 0.57 on),
with your bot's name in place of Buddy:

```lua
hl.window_rule({
    name = "alwaysbot",
    match = { class = "^(alwaysbot-desktop)$", title = "^(Buddy)$" },
    float = true, pin = true, no_blur = true, no_shadow = true, border_size = 0,
})
```

With a `hyprland.conf`, on Hyprland 0.53 to 0.56:

```ini
windowrule = float on, pin on, no_blur on, no_shadow on, border_size 0, match:class ^(alwaysbot-desktop)$, match:title ^(Buddy)$
```

On Hyprland up to 0.52:

```ini
windowrulev2 = float, class:^(alwaysbot-desktop)$, title:^(Buddy)$
windowrulev2 = pin, class:^(alwaysbot-desktop)$, title:^(Buddy)$
windowrulev2 = noblur, class:^(alwaysbot-desktop)$, title:^(Buddy)$
windowrulev2 = noshadow, class:^(alwaysbot-desktop)$, title:^(Buddy)$
windowrulev2 = noborder, class:^(alwaysbot-desktop)$, title:^(Buddy)$
```

The title keeps the rules off the settings window. `hyprctl clients` shows
the class and title your system reports, should they differ. On GNOME the
window menu (Alt+Space) has "Always on Top"; KDE has window rules under
System Settings; Sway has `for_window [app_id="alwaysbot-desktop"] floating enable, sticky enable`.

**The Info Sheet.** Long answers open in a window of their own titled
"Info Sheet". It opens only as tall as its text needs and grows while the
answer comes in; drag its bottom right corner to resize it (double-click
the corner for the usual size). The width you drag to is kept for every
sheet, and the height becomes the most a sheet takes. The app always sets
the window's size itself, which most tiling desktops (Hyprland among them)
take as a sign to float it rather than tile it. If yours tiles it anyway,
or to drop its border and shadow, on Hyprland:

```lua
hl.window_rule({
    name = "alwaysbot-sheet",
    match = { class = "^(alwaysbot-desktop)$", title = "^(Info Sheet)$" },
    float = true, no_blur = true, no_shadow = true, border_size = 0,
})
```

With a `hyprland.conf`, on 0.53 to 0.56:

```ini
windowrule = float on, no_blur on, no_shadow on, border_size 0, match:class ^(alwaysbot-desktop)$, match:title ^(Info Sheet)$
```

Up to 0.52, `windowrulev2 = float, class:^(alwaysbot-desktop)$, title:^(Info Sheet)$`
and the same for `noblur`, `noshadow` and `noborder`. Leave out a `size`
rule: the sheet sizes itself. Wayland does not let the app place it, so the
desktop decides where it opens.

The 📌 button pins the sheet. On Hyprland and Sway, AlwaysBot asks the
desktop to pin it, which keeps it in front of other windows and on every
workspace. Other Wayland desktops do not let an app keep a window in
front, so the button is hidden there; GNOME's window menu (Alt+Space) has
"Always on Top". On X11 and a Mac it keeps the sheet in front.

**The canvas.** The [canvas](canvas.md) floats, resizes and pins the same
way. If your desktop tiles it anyway, use the same rules with the title
`AlwaysBot canvas`.

**Tiling the canvas.** The canvas can be tiled like any other window, for example on a workspace of
its own. Turn on **Let a tiling desktop tile the canvas** in Settings, under
**Look** (`canvas_tiling = true` under `[bot]`). It is off by default. A canvas
that is open moves into a tile when you save.

- The desktop chooses the size, and the sheets move to fit. The canvas's own
  resize handles are gone while it is tiled; use your desktop's resize keys.
- Drag it by its bar where the desktop moves tiled windows that way.
- 📌 lifts it out of its tile, in front and on every workspace. Pressing it
  again puts it back.
- Float it with your desktop's own key and it has its handles again. The size
  you drag it to there is remembered, and never the size of a tile.

Copy buttons put text on the clipboard through the window itself, and
where that is blocked through `wl-copy` (Wayland) or `xclip` (X11), so
install `wl-clipboard` if copying fails.

**The hotkey.** Wayland does not let an app register a global hotkey, so
`voice.hotkey` and `voice.selection_hotkey` are not active there. Bind a key in the desktop instead. On
Hyprland:

```lua
hl.bind("CTRL + ALT + space", hl.dsp.exec_cmd("alwaysbot-desktop --talk"))
hl.bind("CTRL + ALT + S", hl.dsp.exec_cmd("alwaysbot-desktop --ask-screen"))  -- ask about a part of the screen
hl.bind("CTRL + ALT + A", hl.dsp.exec_cmd("alwaysbot-desktop --ask-selection"))
```

or, in a `hyprland.conf` (up to 0.56):

```ini
bind = CTRL ALT, space, exec, alwaysbot-desktop --talk
bind = CTRL ALT, S, exec, alwaysbot-desktop --ask-screen   # ask about a part of the screen
bind = CTRL ALT, A, exec, alwaysbot-desktop --ask-selection
```

The second one needs `sudo apt install grim slurp`; see
[Clipboard, screen and notifications](context.md). The third hands the
selected text to the bot and needs `wl-paste`
(`sudo apt install wl-clipboard`); it is untested on Hyprland so far. See
[Ask about selected text](desktop.md#ask-about-selected-text).

**Starting at login.** Hyprland and Sway don't read XDG autostart entries,
so there `alwaysbot autostart on` and the settings switch add a marked
start line to your configuration instead; see
[Start at login](desktop.md#start-at-login).

**Messages at startup.** `Gtk-WARNING: gtk_window_set_titlebar() called on a
realized window` and `libayatana-appindicator is deprecated` come from the
window and tray libraries, on every start, and mean nothing is wrong. On
GNOME, `Gtk-CRITICAL: gtk_widget_get_scale_factor: assertion
'GTK_IS_WIDGET (widget)' failed` shows twice at start; it comes from the same
libraries and is harmless too. Audio
libraries no longer print their own device probing; set
`ALWAYSBOT_AUDIO_DEBUG=1` to see it when you are chasing a sound problem.

**Pet mode.** On Wayland the roaming pet needs the layer-shell protocol
(Hyprland, Sway, KDE Plasma; not GNOME) and `libgtk-layer-shell0`. On
Hyprland it is a layer surface with the namespace `alwaysbot-pet`, so
`layerrule`s match it and window rules do not. On GNOME the pet roams
through XWayland: press **Restart as a pet** in the welcome window, or the
paw button under the face and then the same button in its chat (or start `alwaysbot-desktop --x11` yourself); once
pet mode is on that way, later starts use XWayland by themselves until you
switch to the simple window. Hyprland and Sway put such a pet in a tile like
any other window, so there `--x11` counts for one start only. See
[Pet mode](pet-mode.md).

**GNOME: the tray and the chat.** Stock GNOME shows no tray icons, and some
actions live only in the tray menu (Change who answers…, Quit). The pet switch
is also the paw button under the face.
Install the AppIndicator extension, log in again, then turn it on (steps,
including Debian's extra package, in
[Troubleshooting](troubleshooting.md#no-tray-icon-on-gnome)). Without it, `alwaysbot-desktop --show`, `--toggle-pet` and `--quit`
do the same from a terminal or a keyboard shortcut. GNOME opens the face in
the middle of the screen and the app cannot move it, so the open chat is kept
short enough to fit below; move the window with Super+drag to give it more
room.

**The pet on several monitors.** A layer surface belongs to a monitor, not
a workspace, so Hyprland draws the pet over every workspace of its monitor.
AlwaysBot reads Hyprland's event socket (`.socket2.sock`: `workspace`,
`focusedmon`, `monitoradded`, `monitorremoved`) and its monitor list
(`j/monitors` on `.socket.sock`, as `hyprctl -j monitors` shows it) to
follow you to another monitor (`[pet] monitor`), to hide the pet while
another workspace is shown when it should stay on one (`[pet] workspace =
"stay"`), and to move it off a monitor that is unplugged. It moves the
surface with gtk-layer-shell's own call for choosing a monitor. Other
Wayland desktops leave the pet on the monitor that had focus when it
started, on every workspace; see
[Monitors and workspaces](pet-mode.md#monitors-and-workspaces).
