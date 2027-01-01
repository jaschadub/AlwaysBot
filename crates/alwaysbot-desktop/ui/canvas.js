// The canvas: a window like the Info Sheet with a desk that sheets lie on.
// The bot stays where it is on the screen and answers there.
// Rust holds the sheets, decides where a new one goes and what the words
// typed here mean (src/canvas.rs); this page draws them and says what the
// user did. While a sheet is dragged it follows the pointer here, and Rust
// hears where it ended up.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const { el, body: makeBody } = window.AlwaysBotParts;
  const $ = (id) => document.getElementById(id);

  const root = document.documentElement;
  const desk = $("desk");
  const strip = $("strip");
  const words = $("words");
  const { draw: drawGlance, tile, STARTERS, offered } = window.AlwaysBotGlance;

  const NARROW = 720;
  const WIDTH = 344;
  // Items that need more than a column.
  const ROOMY = new Set(["kanban", "pictures", "line", "calendar"]);
  // Cards with something to press.
  const PRESSED = new Set(["timer", "builds", "controls", "news", "clips", "clock", "home"]);
  const MIN = { w: 240, h: 120 };

  let view = null;
  let desktop = "dark";
  const drawn = new Map(); // id -> the sheet's nodes
  let picked = null; // the selected card, which words typed are about
  let typing = null; // the line that is open: { x, y, about, more }
  let spot = null; // where the next new card is wanted

  const act = (deed) =>
    invoke("canvas_do", { deed }).catch((error) => say(String(error), "trouble"));

  // ───────────── a word from the canvas ─────────────

  let hush = null;
  let line = "";
  function say(text, kind = "", lasts = 6000) {
    clearTimeout(hush);
    line = text;
    const says = $("says");
    says.hidden = !text;
    says.className = kind;
    says.textContent = text;
    says.scrollTop = says.scrollHeight;
    if (text && lasts) hush = setTimeout(() => say(""), lasts);
  }
  const reading = (text) => 5000 + text.length * 60;
  listen("canvas-said", ({ payload }) => say(payload, "trouble", reading(payload)));

  // The bot says its replies itself. Only while it is hidden is a reply to
  // something typed here shown here.
  let alone = false;
  listen("chat", ({ payload: event }) => {
    if (!alone) return;
    if (event.kind === "bot" || event.kind === "shown") {
      const text = line ? `${line}${event.kind === "bot" ? " " : "\n"}${event.text}` : event.text;
      say(text, "", 0);
    } else if (event.kind === "card") say(`${event.big}\n${event.small ?? ""}`.trim(), "", 0);
    else if (event.kind === "note") say(event.text, "note");
    // A permission is asked for and given in one place only.
    else if (event.kind === "ask") say("I have a question for you, in my own chat.", "asking", 0);
    else if (event.kind === "asked") say("");
    else if (event.kind === "done") {
      alone = false;
      clearTimeout(hush);
      if (line) hush = setTimeout(() => say(""), reading(line));
    }
  });

  // The bot is on a reply. Only a sheet it is writing is stopped from here.
  let busy = false;
  let stoppable = false;
  function showStop() {
    $("stop").hidden = !stoppable || !view?.sheets.some((sheet) => sheet.busy);
  }
  listen("face", ({ payload: face }) => {
    busy = face.busy;
    stoppable = face.stoppable;
    showStop();
  });
  invoke("refresh").catch(() => {});

  // ───────────── the look ─────────────

  const NAMES = ["accent", "on_accent"];
  // The app's own accent, for light and dark.
  let usual = null;
  const learn = (look) => {
    usual = look?.palette ?? null;
    dress();
  };
  // What a look sets on the canvas or on one sheet.
  function wear(node, look, theme) {
    const put = (name, value) => {
      if (value === undefined || value === null) delete node.dataset[name];
      else node.dataset[name] = value;
    };
    const whole = node === root;
    const mode = look.mode === "system" || !look.mode ? (whole ? desktop : null) : look.mode;
    // theme.js sets data-theme on the page to the desktop's; the canvas's
    // own choice goes beside it.
    put("mode", mode);
    put("density", look.density);
    put("font", look.font);
    put("corners", look.corners);
    put("contrast", look.contrast);
    put("motion", look.motion);
    put("charts", look.chartPalette);
    if (look.style || whole) {
      const own = !look.style || look.style === "character";
      put("style", own ? root.dataset.sheet || "plain" : look.style);
    } else put("style", null);
    if (look.fontScale) node.style.setProperty("--scale", look.fontScale / 100);
    else node.style.removeProperty("--scale");
    // Without an accent of its own it has the page's, in its own theme.
    const base = whole || mode ? (whole ? null : view.look.palette) ?? usual : null;
    const tints = (look.palette ?? base)?.[mode ?? theme];
    put("tinted", !whole && look.palette ? "" : null);
    for (const name of NAMES) {
      const variable = `--my-${name.replace("_", "-")}`;
      if (tints) node.style.setProperty(variable, tints[name]);
      else node.style.removeProperty(variable);
    }
    return mode ?? theme;
  }

  function dress() {
    if (!view) return;
    const theme = wear(root, view.look, desktop);
    root.dataset.grid = view.look.showGrid === false ? "off" : "on";
    root.dataset.dock = view.look.dock ?? "bottom";
    for (const sheet of view.sheets) {
      const nodes = drawn.get(sheet.id);
      if (nodes) wear(nodes.node, sheet.look, theme);
    }
  }
  invoke("current_look").then(learn).catch(() => {});
  listen("look", learn);
  // theme.js follows the desktop; hear about it once it has.
  new MutationObserver(() => {
    desktop = root.dataset.theme ?? "dark";
    dress();
  }).observe(root, { attributes: true, attributeFilter: ["data-theme", "data-sheet"] });

  // ───────────── boards ─────────────

  const tabs = $("boards");
  const boardForm = $("board");
  const boardName = $("board-name");
  let naming = null; // the board whose name is changed, or "" for a new one
  let sure = false; // asked once whether to remove it

  function drawBoards() {
    const several = view.boards.length > 1;
    $("empty-title").textContent = several
      ? `Nothing on ${view.boards[view.board].name} yet`
      : "Nothing on the canvas yet";
    const key = JSON.stringify([view.boards, view.board]);
    if (tabs.dataset.key === key) return;
    tabs.dataset.key = key;
    const focused = document.activeElement?.closest?.("#boards button")?.dataset.board;
    const all = (several ? view.boards : []).map(({ name, sheets }, n) => {
      const open = n === view.board;
      const tab = el("button", "tab", name);
      tab.type = "button";
      tab.dataset.board = name;
      if (open) tab.setAttribute("aria-current", "true");
      const count = sheets === 1 ? "1 card" : `${sheets} cards`;
      tab.title = open
        ? `${name}, ${count}. Click to rename or remove it`
        : `Open ${name}, ${count}. Drop a card here to move it`;
      tab.addEventListener("click", () => {
        if (!open) {
          showBoard(null);
          act({ do: "board", name });
        } else showBoard(naming === name ? null : name, tab);
      });
      return tab;
    });
    tabs.replaceChildren(...all);
    // The one that was open may be gone.
    if (naming && !view.boards.some(({ name }) => name === naming)) showBoard(null);
    if (focused) {
      [...tabs.children].find((tab) => tab.dataset.board === focused)?.focus();
    }
    openTabInSight();
  }
  const openTabInSight = () =>
    tabs.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  new ResizeObserver(openTabInSight).observe(tabs);
  tabs.addEventListener("wheel", (event) => {
    tabs.scrollLeft += event.deltaX || event.deltaY;
  }, { passive: true });

  // Under its tab, and all of it in sight.
  function placeBoard(left) {
    boardForm.style.left = "0";
    const most = $("bar").offsetWidth - boardForm.offsetWidth - 8;
    boardForm.style.left = `${Math.max(Math.min(left, most), 8)}px`;
  }
  function showBoard(name, by) {
    naming = name;
    sure = false;
    boardForm.hidden = name === null;
    if (name === null) return;
    boardName.value = name;
    boardName.placeholder = "Such as Work";
    $("board-yes").textContent = name ? "Rename" : "Add";
    $("board-remove").hidden = !name;
    $("board-remove").textContent = "Remove";
    placeBoard(by.getBoundingClientRect().left - $("bar").getBoundingClientRect().left);
    boardName.focus();
    boardName.select();
  }
  boardForm.addEventListener("submit", (event) => {
    event.preventDefault();
    const to = boardName.value.trim();
    if (naming === "") act({ do: "newboard", name: to });
    else if (to && to !== naming) act({ do: "renameboard", name: naming, to });
    showBoard(null);
  });
  $("board-remove").addEventListener("click", async () => {
    const name = naming;
    const { sheets } = view.boards.find((board) => board.name === name) ?? { sheets: 0 };
    if (sheets && !sure) {
      sure = true;
      $("board-remove").textContent = `Remove with ${sheets === 1 ? "its card" : `its ${sheets} cards`}?`;
      placeBoard(boardForm.offsetLeft);
      return;
    }
    showBoard(null);
    await act({ do: "removeboard", name });
    if (!view.boards.some((board) => board.name === name)) {
      say(`${name} is gone. “Bring it back” undoes that.`);
    }
  });
  document.addEventListener("pointerdown", (event) => {
    if (naming !== null && !event.target.closest("#board, #boards, #tools")) showBoard(null);
  });

  // The tab of another board under the pointer, for a sheet dragged there.
  function tabAt(event) {
    const tab = document.elementFromPoint(event.clientX, event.clientY)?.closest?.(".tab");
    const over = tab && !tab.hasAttribute("aria-current") ? tab : null;
    for (const other of tabs.children) other.classList.toggle("over", other === over);
    return over?.dataset.board;
  }

  // ───────────── sheets ─────────────

  // The scrollbar the desk has when the sheets are in rows does not count,
  // or it would change what it depends on.
  const room = () => ({ x: 0, y: 0, w: desk.offsetWidth, h: desk.offsetHeight });
  // Sheets in rows that scroll, without places of their own.
  const narrow = () => desk.offsetWidth < NARROW || Boolean(view?.crowded);
  function flow() {
    document.body.classList.toggle("narrow", narrow());
    document.body.classList.toggle("crowded", narrow() && desk.offsetWidth >= NARROW);
  }

  function lay(nodes, place) {
    const { style } = nodes.node;
    style.left = `${place.x}px`;
    style.top = `${place.y}px`;
    style.width = `${place.w}px`;
    style.height = `${place.h}px`;
    nodes.place = place;
  }

  // The height a sheet needs to show everything on it.
  function natural(nodes, width) {
    const { node, page } = nodes;
    const before = [node.style.width, node.style.height];
    // At its full height there is nothing to scroll, and the place is lost.
    const at = page.scrollTop;
    node.style.width = `${width}px`;
    node.style.height = "auto";
    const height = node.offsetHeight + page.scrollHeight - page.clientHeight;
    [node.style.width, node.style.height] = before;
    if (at) page.scrollTop = at;
    return Math.ceil(height);
  }

  // A new sheet asks for a place; one nobody resized yet follows its text.
  function settle(sheet, nodes) {
    if (narrow() || sheet.rolled || (sheet.small && sheet.place)) return;
    const most = room().h - 36;
    if (!sheet.place) {
      if (nodes.asked) return;
      nodes.asked = true;
      // Still being fetched, the weather already gets the room it needs.
      const weather = sheet.origin.feed?.kind === "weather";
      const item = sheet.item?.asks ? null : sheet.item;
      const roomy = weather || ROOMY.has(item?.kind) || sheet.item?.kind === "kanban";
      const music = sheet.origin.feed?.kind === "music" || PRESSED.has(sheet.origin.feed?.kind);
      const wide = roomy || nodes.page.querySelector("th:nth-child(4)") ? 560 : item || music ? 400 : WIDTH;
      // An answer still to come gets room to grow into.
      const coming = sheet.busy || sheet.waiting ? 300 : 0;
      // So does an item that first asks whether it may read its source.
      const h = coming || Math.max(natural(nodes, wide), sheet.item?.asks ? 300 : 0);
      // One the user just asked for comes where they typed.
      // Placed again once its contents are there, it stays about there.
      const wished = spot && Date.now() - spot.when < 60_000 ? [spot.x, spot.y] : null;
      const at = nodes.place ? [nodes.place.x, nodes.place.y] : wished;
      if (!nodes.place) spot = null;
      act({ do: "settle", id: sheet.id, w: wide, h: Math.min(Math.max(h, MIN.h), most), at });
      return;
    }
    const { place } = sheet;
    // Only for now, in a window too small for its own place.
    if (sheet.elsewhere) return;
    // These places are for a window that has changed since.
    if (Math.abs(view.room.w - room().w) > 1 || Math.abs(view.room.h - room().h) > 1) return;
    if (sheet.sized || sheet.pinned || nodes.dragging) return;
    if (sheet.busy || sheet.waiting || sheet.item?.asks) return;
    // What all of it needs, so that others can make room for it.
    const whole = Math.max(natural(nodes, place.w), MIN.h);
    if (Math.abs(whole - (nodes.whole ?? sheet.full?.[1] ?? 0)) >= 3) {
      nodes.whole = whole;
      act({ do: "measured", id: sheet.id, w: place.w, h: whole });
    }
    // It grows down, then up, but not over a sheet it did not cover before.
    const beside = view.sheets
      .filter((s) => s.id !== sheet.id && !s.rolled && s.place)
      .map((s) => s.place)
      .filter((p) => p.x < place.x + place.w && place.x < p.x + p.w);
    // On a full canvas it lies over another; growing would hide that one's title.
    if (beside.some((p) => p.y < place.y + place.h && place.y < p.y + p.h)) return;
    const under = beside.filter((p) => p.y >= place.y + place.h).map((p) => p.y - 18);
    const over = beside.filter((p) => p.y + p.h <= place.y).map((p) => p.y + p.h + 18);
    const low = Math.min(room().h - 18, ...under);
    // Moved by the user, it grows down only, from where they put it.
    const high = sheet.moved ? place.y : Math.min(Math.max(18, ...over), place.y);
    const free = Math.max(low - high, sheet.moved ? place.h : 0);
    const h = Math.min(Math.max(Math.min(whole, free), MIN.h), most);
    if (Math.abs(h - place.h) < 3) return;
    const y = sheet.moved ? place.y : Math.max(Math.min(place.y, low - h), 0);
    const next = { ...place, h, y };
    sheet.place = next;
    lay(nodes, next);
    act({ do: "move", id: sheet.id, place: next });
  }

  const from = (sheet) => {
    const { origin } = sheet;
    if (origin.from === "computer") return "This computer";
    if (origin.from === "program") return "Put here by a program";
    if (origin.from === "you") return "Yours";
    if (origin.from === "live" || origin.from === "item") return sheet.source;
    if (sheet.busy) return "Writing…";
    return origin.by ? `By ${origin.by}` : "By the bot";
  };

  function make(sheet) {
    const id = sheet.id;
    const node = el("article", "sheet");
    node.setAttribute("aria-label", sheet.title);
    const bar = el("header");
    const title = el("h2");
    const handle = el("button", "handle");
    handle.type = "button";
    handle.title = "Drag to move; with the arrow keys too, with Shift to resize";
    title.append(handle);
    const button = (text, name, run) => {
      const made = el("button", "quiet", text);
      made.type = "button";
      made.title = name;
      made.setAttribute("aria-label", name);
      made.addEventListener("click", run);
      return made;
    };
    const pin = button("📌", "Keep in front and in place", () =>
      act({ do: "pin", id, on: !current(id)?.pinned }),
    );
    const fold = button("–", "Show it small", () => act({ do: "small", id, on: true }));
    const close = button("✕", "Close (it can be brought back)", () => act({ do: "close", id }));
    const shaping = button("✎", "Change this card", () => typeAt(null, { about: id, more: true }));
    const does0 = el("span", "tools");
    does0.append(shaping, pin, fold, close);
    const dot = el("span", "dot");
    dot.hidden = true;
    bar.append(dot, title, does0);
    const glance = el("div", "glance");
    const flags = el("p", "flags");
    const verdict = el("div", "verdict");

    const page = el("div", "page");
    const body = el("div", "body");
    page.append(body);
    const foot = el("footer");
    const origin = el("span", "origin");
    const asking = button("Ask about this", "Ask the bot about this card", () => toChat(id));
    const again = button("↻", "Read it again", () => act({ do: "refresh", id }));
    const open = button("Page ↗", "Open the page this came from in your browser", () =>
      invoke("canvas_page", { id }).catch((error) => say(String(error), "trouble")),
    );
    const copy = button("Copy", "Copy as text", async () => {
      try {
        await invoke("copy_text", { text: await invoke("canvas_text", { id }) });
        flash(copy, "Copied");
      } catch (error) {
        say(String(error), "trouble");
      }
    });
    const save = button("Save", "Save it as a note", async () => {
      try {
        say(`Saved to ${await invoke("canvas_save", { id })}`, "note");
        flash(save, "Saved");
      } catch (error) {
        say(String(error), "trouble");
      }
    });
    // An item is kept as itself, not as a note of what it says now.
    const keep = button("Keep it", "Add it to your items, for the menu and for changing it later", () =>
      act({ do: "keepitem", id }),
    );
    // The buttons keep together when the line is too short for all.
    const does = el("span", "does");
    does.append(asking, again, open, copy, save, keep);
    foot.append(origin, does);
    const grip = el("div", "grip");
    grip.title = "Drag to resize";
    grip.setAttribute("aria-hidden", "true");
    node.append(bar, glance, page, verdict, flags, foot, grip);

    const nodes = {
      node, page, glance, flags, dot, fold, verdict, handle, pin, origin, asking, again, open, copy, save, keep,
      body: makeBody(body, {
        tick: (part, key, done) => act({ do: "tick", id, part, key, done }),
        add: (part, label) => act({ do: "add", id, part, label }),
        remove: (part, key) => act({ do: "remove", id, part, key }),
        write: (part, text) => act({ do: "write", id, part, text }),
        pick: (part, key) => act({ do: "pick", id, part, key }),
        ask: (text) => toChat(id, text),
        copy: (text) => invoke("copy_text", { text }),
        copyEvent: (text) =>
          invoke("copy_text", { text }).then(
            () => say("Copied.", "note"),
            (error) => say(String(error), "trouble"),
          ),
        mayAskEvent: () => Boolean(current(id)?.can_ask_event),
        askEvent: (event) => toChat(id, "", event),
        menu: showEventMenu,
        // True once it is saved, so that a box can be emptied.
        touch: (at, touch) =>
          invoke("canvas_do", { deed: { do: "entry", id, at, touch } }).then(
            () => true,
            (error) => {
              say(String(error), "trouble");
              return false;
            },
          ),
        find: (tab, text) => act({ do: "find", id, tab, text }),
        run: (at, button) => {
          button.disabled = true;
          invoke("canvas_do", { deed: { do: "run", id, at } })
            .then(
              () => say("I ask you in my chat first.", "note"),
              (error) => say(String(error), "trouble"),
            )
            .finally(() => setTimeout(() => (button.disabled = false), 1500));
        },
        music: (button) => act({ do: "music", id, button }),
        press: (key, value = null, button = null, failed = null) => {
          if (button) button.disabled = true;
          invoke("canvas_do", { deed: { do: "press", id, key, value } })
            .catch((error) => {
              say(String(error), "trouble");
              failed?.();
            })
            // Against a second press before the card is read again.
            .finally(() => button && setTimeout(() => (button.disabled = false), 600));
        },
        player: (player) => act({ do: "player", id, player }),
        keepSong: (part, button) =>
          invoke("canvas_do", { deed: { do: "keepmusic", id, part } }).then(
            () => flash(button, "Saved"),
            (error) => say(String(error), "trouble"),
          ),
        link: askLink,
      }),
    };
    node.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      const small = current(id)?.small;
      if (view.front !== id && !small) act({ do: "raise", id });
      if (current(id)?.news) act({ do: "seen", id });
      pickOut(id);
    }, true);
    // A small one opens with a click that is not on its button.
    let from = null;
    node.addEventListener("pointerdown", (event) => (from = [event.clientX, event.clientY]), true);
    node.addEventListener("click", (event) => {
      if (!current(id)?.small || event.target.closest(".tools, .press, .verdict")) return;
      const still = !from || Math.hypot(event.clientX - from[0], event.clientY - from[1]) < 6;
      if (still) act({ do: "small", id, on: false });
    });
    // Looked at for a moment, what is new on it is no longer new.
    let looking = null;
    node.addEventListener("pointerenter", () => {
      if (current(id)?.news) looking = setTimeout(() => act({ do: "seen", id }), 1500);
    });
    node.addEventListener("pointerleave", () => clearTimeout(looking));
    // Some parts draw themselves only once they are in sight.
    let height = 0;
    new ResizeObserver(() => {
      if (Math.abs(body.offsetHeight - height) < 3) return;
      height = body.offsetHeight;
      requestAnimationFrame(() => {
        const sheet = current(id);
        if (sheet?.place && !sheet.small) settle(sheet, nodes);
      });
    }).observe(body);
    drag(nodes, bar, (place, dx, dy) => ({ ...place, x: place.x + dx, y: place.y + dy }), id, true);
    drag(nodes, grip, (place, dx, dy) => ({
      ...place,
      w: Math.max(place.w + dx, MIN.w),
      h: Math.max(place.h + dy, MIN.h),
    }), id);
    handle.addEventListener("focus", () => pickOut(id));
    handle.addEventListener("keydown", (event) => {
      const [dx, dy] = {
        ArrowLeft: [-20, 0], ArrowRight: [20, 0], ArrowUp: [0, -20], ArrowDown: [0, 20],
      }[event.key] ?? [0, 0];
      if ((!dx && !dy) || !nodes.place || narrow()) return;
      event.preventDefault();
      const p = nodes.place;
      const next = event.shiftKey
        ? { ...p, w: Math.max(p.w + dx, MIN.w), h: Math.max(p.h + dy, MIN.h) }
        : { ...p, x: p.x + dx, y: p.y + dy };
      moved(nodes, id, next);
    });
    return nodes;
  }

  function moved(nodes, id, place) {
    const { w, h } = room();
    // All of it stays in sight. Resized, it stops at the edge.
    const was = current(id)?.place;
    const resized = was && was.x === place.x && was.y === place.y;
    const wide = Math.max(Math.min(place.w, resized ? w - place.x : w), MIN.w);
    const high = Math.max(Math.min(place.h, resized ? h - place.y : h), MIN.h);
    const next = {
      w: wide,
      h: high,
      x: Math.max(Math.min(place.x, w - wide), 0),
      y: Math.max(Math.min(place.y, h - high), 0),
    };
    lay(nodes, next);
    const sheet = current(id);
    if (sheet) {
      const sized = sheet.sized || (was && (was.w !== wide || was.h !== high));
      Object.assign(sheet, { place: next, moved: true, sized });
    }
    act({ do: "move", id, place: next, by_user: true });
  }

  function drag(nodes, by, change, id, moves = false) {
    by.addEventListener("pointerdown", (event) => {
      const pressed = event.target.closest("button");
      if (event.button !== 0 || narrow() || (pressed && pressed !== nodes.handle)) return;
      if (!nodes.place) return;
      const start = { x: event.clientX, y: event.clientY, place: nodes.place };
      by.setPointerCapture(event.pointerId);
      nodes.dragging = true;
      document.body.classList.add("holding");
      let onto = null;
      const follow = (e) => {
        lay(nodes, change(start.place, e.clientX - start.x, e.clientY - start.y));
        onto = moves ? tabAt(e) : null;
        nodes.node.classList.toggle("leaving", Boolean(onto));
      };
      const drop = () => {
        by.removeEventListener("pointermove", follow);
        nodes.dragging = false;
        document.body.classList.remove("holding");
        nodes.node.classList.remove("held", "leaving");
        if (onto) {
          for (const tab of tabs.children) tab.classList.remove("over");
          lay(nodes, start.place);
          act({ do: "moveto", id, board: onto }).then(() => {
            if (!current(id)) say(`Moved to ${onto}.`);
          });
        } else if (nodes.place !== start.place) moved(nodes, id, nodes.place);
      };
      nodes.node.classList.add("held");
      by.addEventListener("pointermove", follow);
      by.addEventListener("lostpointercapture", drop, { once: true });
    });
  }

  function flash(button, text) {
    const before = button.dataset.text ?? button.textContent;
    button.dataset.text = before;
    button.textContent = text;
    setTimeout(() => (button.textContent = before), 1600);
  }

  const current = (id) => view?.sheets.find((sheet) => sheet.id === id);

  function drawSheet(sheet) {
    let nodes = drawn.get(sheet.id);
    if (!nodes) {
      nodes = make(sheet);
      drawn.set(sheet.id, nodes);
      desk.append(nodes.node);
    }
    const { node } = nodes;
    node.hidden = sheet.rolled;
    node.classList.toggle("busy", sheet.busy);
    node.classList.toggle("pinned", sheet.pinned);
    node.classList.toggle("small", Boolean(sheet.small));
    node.classList.toggle("picked", picked === sheet.id);
    nodes.fold.hidden = Boolean(sheet.small);
    nodes.dot.hidden = !sheet.news;
    nodes.dot.title = sheet.news ? `New since you were here: ${sheet.news}` : "";
    nodes.dot.setAttribute("role", "img");
    nodes.dot.setAttribute("aria-label", nodes.dot.title);
    drawSmall(sheet, nodes);
    node.classList.toggle("front", view.front === sheet.id);
    node.style.zIndex = (sheet.pinned ? 100000 : 0) + sheet.z;
    if (nodes.handle.textContent !== sheet.title) nodes.handle.textContent = sheet.title;
    nodes.pin.setAttribute("aria-pressed", sheet.pinned);
    nodes.origin.replaceChildren(el("span", "who", from(sheet)));
    nodes.origin.classList.toggle("live", ["live", "item"].includes(sheet.origin.from));
    // In words, not by color alone.
    if (sheet.origin.away) nodes.origin.append(el("strong", "far", "left this computer"));
    if (sheet.stale) {
      const stale = el("strong", "far", "not refreshed");
      stale.title = sheet.stale;
      nodes.origin.append(stale);
    }
    if (sheet.private) nodes.origin.append(el("strong", "private", "private, not saved"));
    // On a small one they stand alone: they are in sight at any size.
    nodes.flags.replaceChildren(...[...nodes.origin.querySelectorAll("strong")].map((flag) => flag.cloneNode(true)));
    nodes.asking.hidden = !sheet.can_ask;
    nodes.again.hidden = !["computer", "live", "item"].includes(sheet.origin.from) || Boolean(sheet.item?.asks) ||
      ["sample", "nothing"].includes(sheet.origin.item?.source.from);
    nodes.open.hidden = !sheet.page;
    if (sheet.page) nodes.open.textContent = `${sheet.page.label} ↗`;
    nodes.copy.hidden = sheet.busy || Boolean(sheet.item?.asks);
    // The music card has its own ways to keep a song, and there is nothing
    // to keep of a card that is there to be pressed.
    const pressed = PRESSED.has(sheet.origin.feed?.kind);
    nodes.save.hidden = sheet.busy || Boolean(sheet.item) || pressed || sheet.origin.feed?.kind === "music";
    if (pressed || sheet.origin.item?.source.from === "nothing") nodes.copy.hidden = true;
    const { item } = sheet;
    nodes.keep.hidden = !item || item.kept || item.changed || Boolean(item.asks) || sheet.busy || sheet.private;
    // An answer coming in is followed, unless the user scrolled up.
    const { page } = nodes;
    const atEnd = page.scrollTop + page.clientHeight > page.scrollHeight - 40;
    nodes.body.update(sheet);
    drawVerdict(sheet, nodes);
    if (sheet.busy && atEnd) page.scrollTop = page.scrollHeight;
    // Whole now, it is read from its beginning.
    if (nodes.coming && !sheet.busy && atEnd) page.scrollTop = 0;
    nodes.coming = sheet.busy;
    if (sheet.place) nodes.asked = false;
    if (sheet.place && !nodes.dragging) lay(nodes, sheet.place);
    node.classList.toggle("unplaced", !sheet.place);
    settle(sheet, nodes);
  }

  // Its small form. One that waits for a yes shows the question instead.
  function drawSmall(sheet, nodes) {
    const key = sheet.small ? JSON.stringify([sheet.glance, sheet.item?.asks, sheet.busy, sheet.waiting]) : "";
    if (nodes.glanceKey === key) return;
    nodes.glanceKey = key;
    nodes.glance.replaceChildren();
    if (!sheet.small || sheet.item?.asks) return;
    const { big, small, press: has } = sheet.glance;
    if (!big && !small && !has) {
      if (sheet.waiting || sheet.busy) nodes.glance.append(el("p", "less", "One moment…"));
      return;
    }
    const { id } = sheet;
    const press = {
      tap: ({ at, tap }) => ({ do: "entry", id, at, touch: { what: "tap", tap } }),
      run: ({ at }) => ({ do: "run", id, at }),
      press: ({ key: to }) => ({ do: "press", id, key: to, value: null }),
      music: ({ button }) => ({ do: "music", id, button }),
    };
    drawGlance(nodes.glance, sheet.glance, (what, button) => {
      button.disabled = true;
      act(press[what.do](what)).finally(() => setTimeout(() => (button.disabled = false), 600));
      if (what.do === "run") say("I ask you in my chat first.", "note");
    });
  }

  // ───────────── changing a card ─────────────

  const KINDS = {
    pictures: "Wall of pictures", cards: "Cards", table: "Table", bars: "Bars", pie: "Pie",
    line: "Line over time", timeline: "Timeline", budget: "Budget", converter: "Converter",
    calendar: "Calendar", kanban: "Kanban board", status: "Status lights",
  };
  const PACES = [
    [5, "5 minutes"], [15, "15 minutes"], [30, "30 minutes"], [60, "hour"], [180, "3 hours"],
    [1440, "day"],
  ];

  const press = (text, run, className = "") => {
    const button = el("button", className, text);
    button.type = "button";
    button.addEventListener("click", run);
    return button;
  };

  // What an item waits for: a yes to what it reads, or to a change.
  function drawVerdict(sheet, nodes) {
    const { item, id } = sheet;
    const key = JSON.stringify([item?.asks, item?.changed, sheet.busy, sheet.small]);
    if (nodes.verdictKey === key) return;
    nodes.verdictKey = key;
    const { verdict } = nodes;
    verdict.replaceChildren();
    verdict.hidden = true;
    nodes.node.classList.toggle("asks", Boolean(item?.asks));
    if (!item) return;
    if (item.asks) {
      const [question, detail] = item.asks;
      verdict.append(el("p", "", question));
      if (detail) verdict.append(el("p", "detail", detail));
      // Nobody agrees to something that is not all in sight.
      const long = detail && detail.length > 40;
      verdict.append(
        sheet.small && long
          ? press("Read and answer", () => act({ do: "small", id, on: false }), "main")
          : press("Allow", () => act({ do: "allow", id }), "main"),
        press("Not now", () => act({ do: "close", id })),
      );
    } else if (sheet.busy) {
      verdict.append(el("p", "", "Working on it…"));
    } else if (item.changed) {
      verdict.append(
        el("p", "", "Like this?"),
        press("Keep it", () => act({ do: "keepitem", id }), "main"),
        press("Change back", () => act({ do: "undoitem", id })),
      );
    }
    verdict.hidden = !verdict.children.length;
  }

  // The choices of an item, under the line that stands beside it.
  let shapeKey = "";
  function drawShape() {
    const shape = $("shape");
    const sheet = typing?.more ? current(typing.about) : null;
    const item = sheet?.item;
    const on = Boolean(item) && !item.asks;
    shape.hidden = !on;
    const recipe = { sort: "", show: 0, ...sheet?.origin.item };
    const sorted = recipe.order || recipe.sort;
    const key = on ? JSON.stringify([sheet.id, item, sorted, recipe.show, recipe.tabs, recipe.search]) : "";
    if (shapeKey === key) return;
    shapeKey = key;
    if (!on) {
      shape.replaceChildren();
      return;
    }
    const { id } = sheet;
    const pick = (set, to) => act({ do: "shape", id, pick: { set, to } });
    // Built again with every change, it keeps the focus.
    const focus = shape.contains(document.activeElement) ? document.activeElement.dataset.set : null;
    const rows = [];
    const row = (label, ...what) => {
      const line = el("div", "row");
      line.append(el("span", "", label), ...what);
      rows.push(line);
    };
    const list = (set, label, options, now, read = (value) => value) => {
      const select = el("select");
      select.dataset.set = set;
      select.setAttribute("aria-label", label);
      for (const [value, text] of options) {
        const option = el("option", "", text);
        option.value = value;
        option.selected = value === now;
        select.append(option);
      }
      select.addEventListener("change", () => pick(set, read(select.value)));
      return select;
    };
    if (item.kind) {
      const kinds = item.kinds.filter((kind) => kind !== "converter" || item.kind === kind);
      row("Show as", list("kind", "Show as", kinds.map((kind) => [kind, KINDS[kind]]), item.kind));
    }
    if (item.by !== null && item.kind === "kanban" && item.fields.length > 1) {
      const fields = item.fields.map((name) => [name, name.replaceAll(/[_.]/g, " ")]);
      if (!item.fields.includes(item.by)) fields.unshift([item.by, item.by || "Picked for you"]);
      row("Columns by", list("by", "Columns by", fields, item.by));
    }
    if (item.size) {
      row(
        "Pictures",
        ...[["small", "Small"], ["medium", "Medium"], ["large", "Large"]].map(([size, text]) => {
          const button = press(text[0], () => pick("size", size));
          button.title = text;
          button.setAttribute("aria-label", text);
          button.dataset.set = `size-${size}`;
          button.setAttribute("aria-pressed", item.size === size);
          return button;
        }),
      );
    }
    if (item.fields.length > 1) {
      const down = sorted.startsWith("-");
      const by = sorted.replace(/^-/, "");
      const fields = item.fields.map((name) => [name, name.replaceAll(/[_.]/g, " ")]);
      if (by && !item.fields.includes(by)) fields.push([by, by]);
      const turn = press(down ? "↓" : "↑", () => pick("sort", down ? by : `-${by}`));
      turn.dataset.set = "turn";
      turn.hidden = !by;
      turn.title = down ? "Highest first. Turn around" : "Lowest first. Turn around";
      turn.setAttribute("aria-label", turn.title);
      row(
        "Sort by",
        list("sort", "Sort by", [["", "As it comes"], ...fields], by, (name) => name && (down || !by ? `-${name}` : name)),
        turn,
      );
      const shown = [0, 3, 5, 10, 20, 40];
      if (!shown.includes(recipe.show)) shown.push(recipe.show);
      row("How many", list("show", "How many", shown.map((n) => [n, n ? `Only ${n}` : "All"]), recipe.show, Number));
    }
    if (item.fields.length > 1) {
      const fields = item.fields.map((name) => [name, name.replaceAll(/[_.]/g, " ")]);
      const tabs = recipe.tabs ?? "";
      if (tabs && !item.fields.includes(tabs)) fields.push([tabs, tabs]);
      const search = press("Search", () => pick("search", !recipe.search));
      search.dataset.set = "search";
      search.setAttribute("aria-pressed", Boolean(recipe.search));
      search.title = "A box to search in";
      row("Tabs by", list("tabs", "Tabs by", [["", "No tabs"], ...fields], tabs), search);
    }
    if (!["sample", "nothing", "mine"].includes(recipe.source.from)) {
      const paces = PACES.some(([n]) => n === item.every) ? PACES : [...PACES, [item.every, `${item.every} minutes`]];
      row("Read every", list("minutes", "Read every", paces, item.every, Number));
    }
    for (const [watch, label, past] of item.alerts) {
      const off = press("Stop", () => act({ do: "unwatch", id, watch }));
      off.setAttribute("aria-label", `Stop telling me about ${label}`);
      const words = el("span", "tells", past ? `${label} (now)` : label);
      row("Tells you", words, off);
    }
    const file = press("Save as a file", async () => {
      try {
        say(`Saved to ${await invoke("canvas_export", { id })}`, "note");
      } catch (error) {
        say(String(error), "trouble");
      }
    });
    file.title = "To hand to somebody. How much you hold of a coin is left out.";
    const last = el("div", "row");
    last.append(file);
    if (item.kept) {
      last.append(press("Take it off my items", () => act({ do: "forget", name: recipe.name })));
    }
    rows.push(last);
    const choices = el("div", "choices");
    choices.append(...rows);
    shape.replaceChildren(choices);
    if (focus) shape.querySelector(`[data-set="${focus}"]`)?.focus();
  }

  let fresh = null; // a new sheet yet to be brought into sight
  function draw() {
    const ids = new Set(view.sheets.map((sheet) => sheet.id));
    for (const [id, nodes] of drawn) {
      if (ids.has(id)) continue;
      nodes.node.remove();
      drawn.delete(id);
    }
    drawBoards();
    flow();
    const known = new Set(drawn.keys());
    for (const sheet of view.sheets) drawSheet(sheet);
    // In rows a new sheet comes last, maybe out of sight. Whether they
    // stand in rows is known once it has asked for its place.
    const added = view.sheets.findLast((sheet) => !sheet.rolled && !known.has(sheet.id));
    if (added && known.size) fresh = added.id;
    const latest = fresh && current(fresh);
    if (latest && !latest.rolled && narrow()) {
      drawn.get(fresh).node.scrollIntoView({ block: "nearest" });
      fresh = null;
    } else if (!latest || latest.rolled || latest.place) fresh = null;
    showStop();
    dress();
    if (picked && !current(picked)) picked = null;
    $("empty").hidden = view.sheets.length > 0;
    $("since").hidden = !view.since;
    $("since").textContent = view.since ?? "";
    $("since").title = view.since ?? "";
    $("back").hidden = !view.closed;
    $("back").textContent = view.closed_board ? "Bring back the last removed board" : "Bring back the last closed card";
    drawTyping();
    document.body.classList.toggle("private", view.private);
    strip.replaceChildren(
      ...view.sheets
        .filter((sheet) => sheet.rolled)
        .map((sheet) => {
          const button = el("button", "scroll-tab", sheet.title);
          button.type = "button";
          button.title = `Unroll ${sheet.title}`;
          button.addEventListener("click", () => act({ do: "raise", id: sheet.id }));
          return button;
        }),
    );
    drawTrial();
    drawLook();
  }

  listen("canvas", ({ payload }) => {
    view = payload;
    draw();
  });
  listen("canvas-sheet", ({ payload: sheet }) => {
    if (!view) return;
    const at = view.sheets.findIndex((s) => s.id === sheet.id);
    if (at < 0) return;
    view.sheets[at] = sheet;
    drawSheet(sheet);
    drawTyping();
    wear(drawn.get(sheet.id).node, sheet.look, root.dataset.mode);
  });

  // ───────────── a look on trial ─────────────

  let ticking = null;
  function drawTrial() {
    clearInterval(ticking);
    const { trial } = view;
    $("trial").hidden = !trial;
    if (!trial) return;
    const where = trial.sheet ? ` on ${current(trial.sheet)?.title ?? "this sheet"}` : "";
    $("trial-words").textContent = `Trying ${trial.words}${where}.`;
    let left = trial.seconds;
    const show = () => ($("trial-left").textContent = `changes back in ${Math.max(left, 0)} s`);
    show();
    ticking = setInterval(() => {
      left -= 1;
      show();
    }, 1000);
  }
  $("keep").addEventListener("click", () => act({ do: "keep" }));
  $("undo").addEventListener("click", () => act({ do: "undo" }));

  // ───────────── the Look panel ─────────────

  const CHOICES = [
    ["mode", "Light or dark", [["system", "As desktop"], ["light", "Light"], ["dark", "Dark"]]],
    ["accent", "Accent", [
      ["character", "Character's"], ["teal", "Teal"], ["blue", "Blue"], ["violet", "Violet"],
      ["pink", "Pink"], ["orange", "Orange"], ["green", "Green"],
    ]],
    ["style", "Sheets", [
      ["character", "Character's"], ["plain", "Plain"], ["paper", "Paper"],
      ["terminal", "Terminal"], ["parchment", "Parchment"], ["scroll", "Scroll"],
    ]],
    ["fontScale", "Text", [
      [90, "Small"], [100, "Usual"], [115, "Larger"], [130, "Large"], [160, "Huge"],
    ]],
    ["font", "Letters", [["system", "Style's own"], ["sans", "Sans"], ["serif", "Serif"], ["mono", "Mono"]]],
    ["density", "Spacing", [["compact", "Compact"], ["comfortable", "Usual"], ["spacious", "Roomy"]]],
    ["contrast", "Contrast", [["standard", "Usual"], ["high", "High"]]],
    ["motion", "Motion", [["system", "As desktop"], ["reduced", "Less"], ["none", "None"]]],
    ["chartPalette", "Charts", [["default", "Accent"], ["colorblind", "Color-blind safe"], ["mono", "Gray"]]],
    ["showGrid", "Desk", [[true, "Dotted"], [false, "Plain"]], true],
    ["dock", "Rolled up", [["left", "Left"], ["bottom", "Below"], ["right", "Right"]], true],
  ];
  const USUAL = {
    mode: "system", accent: "character", style: "character", fontScale: 100, font: "system",
    density: "comfortable", contrast: "standard", motion: "system", chartPalette: "default",
    showGrid: true, dock: "bottom",
  };
  let lookFor = null; // one sheet's id, or the whole canvas

  function drawLook() {
    const panel = $("look");
    if (panel.hidden) return;
    const sheet = lookFor && current(lookFor);
    if (lookFor && !sheet) lookFor = null;
    const look = sheet ? sheet.look : view.look;
    const focused = document.activeElement?.dataset?.look;
    const head = el("p", "scope");
    const target = view.sheets.find((s) => s.id === (lookFor ?? view.front));
    for (const [id, name] of [[null, "Whole canvas"], ...(target ? [[target.id, target.title]] : [])]) {
      const button = el("button", "", name);
      button.type = "button";
      button.dataset.look = `scope-${id}`;
      button.setAttribute("aria-pressed", lookFor === id);
      button.addEventListener("click", () => {
        lookFor = id;
        drawLook();
      });
      head.append(button);
    }
    const rows = CHOICES.filter(([, , , whole]) => !sheet || !whole).map(([name, label, options]) => {
      const row = el("div", "row");
      row.setAttribute("role", "group");
      row.setAttribute("aria-label", label);
      row.append(el("span", "", label));
      const now = look[name] ?? (sheet ? undefined : USUAL[name]);
      for (const [value, text] of options) {
        const button = el("button", "", text);
        button.type = "button";
        button.dataset.look = `${name}-${value}`;
        button.setAttribute("aria-pressed", now === value);
        button.addEventListener("click", () =>
          act({
            do: "look",
            sheet: lookFor,
            changes: { [name]: value },
            words: `${label.toLowerCase()}: ${text.toLowerCase()}`,
          }),
        );
        row.append(button);
      }
      return row;
    });
    const foot = el("p", "scope");
    const reset = el("button", "", "Back to how it came");
    reset.type = "button";
    reset.addEventListener("click", () => act({ do: "reset", sheet: lookFor }));
    foot.append(reset, el("span", "faint", "Or just say it: “darker, with bigger text”."));
    panel.replaceChildren(head, ...rows, foot);
    if (focused) panel.querySelector(`[data-look="${CSS.escape(focused)}"]`)?.focus();
  }
  function showLook(on) {
    $("look").hidden = !on;
    if (on) drawLook();
  }
  $("look-open").addEventListener("click", () => {
    showTools(false);
    showLook(true);
    $("look").querySelector("button")?.focus();
  });
  document.addEventListener("pointerdown", (event) => {
    if (!$("look").hidden && !event.target.closest("#look, #trial")) showLook(false);
  });

  // ───────────── the menu in the bar ─────────────

  function showTools(on) {
    $("tools").hidden = !on;
    $("more").setAttribute("aria-expanded", on);
    if (on) $("tidy").focus();
  }
  $("more").addEventListener("click", () => showTools($("tools").hidden));
  $("tools").addEventListener("keydown", (event) => {
    const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!by) return;
    event.preventDefault();
    const all = [...$("tools").querySelectorAll("button:not([hidden])")];
    all[(all.indexOf(document.activeElement) + by + all.length) % all.length].focus();
  });
  document.addEventListener("pointerdown", (event) => {
    if (!$("tools").hidden && !event.target.closest("#tools, #more")) showTools(false);
  });
  for (const [name, run] of [
    ["tidy", () => act({ do: "tidy" })],
    ["all-small", () => view.sheets.filter((s) => !s.rolled && !s.small).forEach((s) => act({ do: "small", id: s.id, on: true }))],
    ["back", () => act({ do: "back" })],
    ["board-new", () => showBoard("", $("more"))],
  ]) {
    $(name).addEventListener("click", () => {
      showTools(false);
      run();
    });
  }

  // ───────────── a line to type on, anywhere ─────────────

  const line2 = $("type");
  let hovered = null; // where the pointer is on the empty desk
  desk.addEventListener("pointermove", (event) => {
    hovered = event.target === desk || event.target.id === "empty" ? [event.clientX, event.clientY] : null;
  }, { passive: true });
  desk.addEventListener("pointerleave", () => (hovered = null));

  function pickOut(id) {
    if (picked === id) return;
    picked = id;
    for (const [other, nodes] of drawn) nodes.node.classList.toggle("picked", other === id);
    // An empty line is not left beside another card.
    if (typing && !words.value.trim() && typing.about !== id) stopTyping();
  }

  // Opens the line: at a point of the desk, beside the card `about`, or
  // where the pointer is. What it makes comes to that spot.
  function typeAt(point, { about = null, more = false, text = null } = {}) {
    const sheet = about && current(about);
    const free = point ?? hovered;
    const box = desk.getBoundingClientRect();
    const [x, y] = free ?? [box.left + box.width / 2 - 190, box.top + box.height * 0.36];
    typing = { x, y, about: sheet ? about : null, more: more && Boolean(sheet), free: Boolean(free) };
    if (sheet) pickOut(about);
    if (text !== null) words.value = text;
    line2.hidden = false;
    showLook(false);
    drawTyping();
    words.focus();
    mean();
  }

  function stopTyping() {
    typing = null;
    words.value = "";
    line2.hidden = true;
    drawTyping();
    if (document.activeElement === document.body) desk.focus({ preventScroll: true });
  }

  // Beside its card where there is room, or on the desk; always in sight.
  function drawTyping() {
    if (typing?.about && !current(typing.about)) {
      Object.assign(typing, { about: null, more: false });
    }
    drawShape();
    if (!typing) return;
    const sheet = current(typing.about);
    line2.classList.toggle("beside", Boolean(sheet));
    $("type-about").hidden = !sheet;
    $("type-about").textContent = sheet ? sheet.title : "";
    words.placeholder = sheet ? "Say what to change, or ask" : "Say what you want to see, or ask";
    drawIdeas(sheet);
    const frame = $("frame").getBoundingClientRect();
    const { offsetWidth: w, offsetHeight: h } = line2;
    const gap = 10;
    let { x, y } = typing;
    if (sheet && !sheet.rolled) {
      const card = drawn.get(sheet.id).node.getBoundingClientRect();
      y = card.top;
      if (card.right + gap + w <= frame.right - 8) x = card.right + gap;
      else if (card.left - gap - w >= frame.left + 8) x = card.left - gap - w;
      else {
        // Under it, or over its lower part, but never over what changes.
        x = card.left;
        y = card.bottom + gap + h <= frame.bottom - 8 ? card.bottom + gap : card.top - gap - h;
        if (y < frame.top + 48) y = frame.bottom - h - 12;
      }
    }
    const keep = (at, low, high) => Math.max(Math.min(at, high), low);
    line2.style.left = `${keep(x - frame.left, 8, frame.width - w - 8)}px`;
    line2.style.top = `${keep(y - frame.top, 48, frame.height - h - 8)}px`;
  }

  let ideasKey = "";
  function drawIdeas(sheet) {
    const ideas = sheet && !sheet.item?.asks ? sheet.ideas ?? [] : [];
    const more = Boolean(sheet?.item) && !sheet.item.asks;
    const key = JSON.stringify([sheet?.id, ideas, more, typing.more, sheet?.item?.changed]);
    if (key === ideasKey) return;
    ideasKey = key;
    const all = ideas.map((idea) => {
      const button = press(idea, () => tell(idea));
      return button;
    });
    if (more) {
      const button = press(typing.more ? "Fewer choices" : "More choices", () => {
        typing.more = !typing.more;
        drawTyping();
      }, "faint");
      button.setAttribute("aria-expanded", typing.more);
      all.push(button);
    }
    $("ideas").replaceChildren(...all);
  }

  // What Enter would do, while it is typed. Only the newest answer counts.
  let asks = 0;
  let meaning = null;
  function mean() {
    clearTimeout(meaning);
    const text = words.value.trim();
    const mine = ++asks;
    const show = (means) => {
      const node = $("means");
      node.className = means?.away ? "away" : "";
      node.replaceChildren();
      if (!means) return;
      node.append(el("strong", "", means.does));
      if (means.how) node.append(` ${means.how}`);
      // It grew or shrank.
      drawTyping();
    };
    if (!text) {
      show(null);
      return;
    }
    meaning = setTimeout(async () => {
      const means = await invoke("canvas_means", { text, sheet: typing?.about ?? null }).catch(() => null);
      if (mine === asks && typing) show(means);
    }, 70);
  }
  words.addEventListener("input", mean);

  // Does it, or sends it to the bot: one Enter either way.
  async function tell(text) {
    const about = typing?.about ?? null;
    if (typing?.free) {
      const box = desk.getBoundingClientRect();
      spot = { x: typing.x - box.left, y: typing.y - box.top, when: Date.now() };
    }
    try {
      say("");
      const said = await invoke("canvas_say", { text, busy, sheet: about });
      alone = said.alone;
      if (said.line) say(said.line);
      localStorage.setItem("typed", Number(localStorage.getItem("typed") ?? 0) + 1);
      hint();
      // Beside a card the next change may follow.
      if (about && current(about) && said.line) {
        words.value = "";
        mean();
        words.focus();
      } else stopTyping();
      return true;
    } catch (error) {
      spot = null;
      const node = $("means");
      node.className = "trouble";
      node.textContent = String(error);
      if (!typing) say(String(error), "trouble");
      else drawTyping();
      return false;
    }
  }
  line2.addEventListener("submit", (event) => {
    event.preventDefault();
    const text = words.value.trim();
    if (text) tell(text);
  });

  // An empty spot: a click lets go of what is selected, or begins a line.
  desk.addEventListener("click", (event) => {
    if (event.target !== desk && !event.target.closest("#empty")) return;
    if (event.target.closest("button")) return;
    if (typing || picked) {
      if (!words.value.trim()) stopTyping();
      pickOut(null);
      return;
    }
    typeAt([event.clientX, event.clientY]);
  });
  // The bar and the foot let go of it too.
  document.addEventListener("pointerdown", (event) => {
    if (!event.target.closest("#bar, #ledge") || event.target.closest("button, input")) return;
    if (typing && !words.value.trim()) stopTyping();
    pickOut(null);
  });

  // The hint goes once the user knows.
  function hint() {
    $("hint").classList.toggle("known", Number(localStorage.getItem("typed") ?? 0) >= 5);
  }
  hint();

  // A question about a sheet is asked in the bot's chat.
  function toChat(id, text = "", event = null) {
    invoke("canvas_to_chat", { id, text, event }).catch((error) => say(String(error), "trouble"));
  }

  // The menu of one event of a log, at the pointer or under the event.
  const eventMenu = el("div");
  eventMenu.id = "event-menu";
  eventMenu.hidden = true;
  eventMenu.setAttribute("role", "menu");
  document.body.append(eventMenu);
  let menuFrom = null;
  function hideEventMenu(back) {
    if (eventMenu.hidden) return;
    eventMenu.hidden = true;
    // A log that was drawn again has the event as another node.
    const key = menuFrom?.dataset.key;
    const from = menuFrom?.isConnected
      ? menuFrom
      : [...document.querySelectorAll(".log li > button")].find((line) => line.dataset.key === key);
    menuFrom = null;
    if (back) from?.focus();
  }
  function showEventMenu(press, from, deeds) {
    menuFrom = from;
    eventMenu.replaceChildren(
      ...deeds.map(([name, deed]) => {
        const button = el("button", "", name);
        button.type = "button";
        button.setAttribute("role", "menuitem");
        button.addEventListener("click", () => {
          hideEventMenu(true);
          deed();
        });
        return button;
      }),
    );
    eventMenu.hidden = false;
    const box = from.getBoundingClientRect();
    const at = press ? [press.clientX, press.clientY] : [box.left + 12, box.top + 24];
    const { offsetWidth: wide, offsetHeight: high } = eventMenu;
    eventMenu.style.left = `${Math.max(4, Math.min(at[0], innerWidth - wide - 4))}px`;
    eventMenu.style.top = `${Math.max(4, Math.min(at[1], innerHeight - high - 4))}px`;
    eventMenu.firstChild.focus();
  }
  eventMenu.addEventListener("keydown", (event) => {
    if (event.key === "Tab") {
      event.preventDefault();
      hideEventMenu(true);
    }
    const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!by) return;
    event.preventDefault();
    const all = [...eventMenu.querySelectorAll("button")];
    all[(all.indexOf(document.activeElement) + by + all.length) % all.length].focus();
  });
  document.addEventListener("pointerdown", (event) => {
    if (!event.target.closest("#event-menu")) hideEventMenu(false);
  });
  document.addEventListener("wheel", () => hideEventMenu(false), { passive: true });
  window.addEventListener("blur", () => hideEventMenu(false));

  // ───────────── the cards to pick from ─────────────

  const menu = $("menu");
  const find = $("find");
  // Begins a request for the user to finish.
  const begin = (text) => typeAt(null, { text });
  const doing = (deed) => {
    showMenu(false);
    if (deed.begin) begin(deed.begin);
    else if (deed.file) $("item-file").click();
    else act(deed);
  };

  $("starters").append(...STARTERS.map((offer) => tile(offer, doing)));

  let groups = [];
  async function showMenu(on) {
    if (on) {
      stopTyping();
      pickOut(null);
      const offers = await invoke("canvas_offers").catch(() => ({ place: false, tools: [] }));
      groups = offered(offers);
    }
    menu.hidden = !on;
    $("pick").setAttribute("aria-expanded", on);
    if (!on) return;
    find.value = "";
    drawOffers();
    find.focus();
  }
  function drawOffers() {
    const wanted = find.value.toLowerCase().split(/\s+/).filter(Boolean);
    const fits = (offer) => {
      const text = `${offer.name} ${offer.also ?? ""}`.toLowerCase();
      return wanted.every((word) => text.includes(word));
    };
    const found = groups
      .map(([name, offers]) => [name, offers.filter(fits)])
      .filter(([, offers]) => offers.length);
    $("offers").replaceChildren(
      ...found.flatMap(([name, offers]) => {
        const all = el("div", "tiles");
        all.append(...offers.map((offer) => tile(offer, doing)));
        return name ? [el("p", "group", name), all] : [all];
      }),
    );
    if (!found.length) {
      $("offers").append(el("p", "faint", "No ready-made card is called that. Press Enter to ask for it."));
    }
    $("offers").scrollTop = 0;
  }
  find.addEventListener("input", drawOffers);
  $("pick").addEventListener("click", () => showMenu(menu.hidden));
  menu.addEventListener("keydown", (event) => {
    const all = [...menu.querySelectorAll(".tile")];
    if (event.key === "Enter" && event.target === find) {
      event.preventDefault();
      const text = find.value.trim();
      if (!text) return;
      if (all.length) all[0].click();
      else {
        showMenu(false);
        typeAt(null, { text });
      }
      return;
    }
    const at = all.indexOf(document.activeElement);
    const across = Math.max(1, all.filter((one) => one.offsetTop === all[0].offsetTop).length);
    const by = { ArrowDown: across, ArrowUp: -across, ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!by || !all.length || (event.target === find && event.key !== "ArrowDown")) return;
    event.preventDefault();
    const next = at < 0 ? 0 : at + by;
    if (next < 0) find.focus();
    else all[Math.min(next, all.length - 1)].focus();
  });
  document.addEventListener("pointerdown", (event) => {
    if (!menu.hidden && !event.target.closest("#menu, #pick")) showMenu(false);
  });
  $("item-file").addEventListener("change", async ({ target }) => {
    const [file] = target.files;
    target.value = "";
    if (!file) return;
    if (file.size > 65_536) say("That file is too long for an item.", "trouble");
    else act({ do: "import", text: await file.text() });
  });
  $("stop").addEventListener("click", () => invoke("cancel"));

  const writes = (node) => node?.matches?.("input:not([type=checkbox], [type=radio]), textarea");
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      if (!eventMenu.hidden) hideEventMenu(true);
      else if (!$("ask").hidden) closeAsk();
      else if (!menu.hidden) {
        showMenu(false);
        $("pick").focus();
      } else if (!$("tools").hidden) {
        showTools(false);
        $("more").focus();
      } else if (naming !== null) {
        showBoard(null);
        $("more").focus();
      } else if (typing) {
        const back = drawn.get(typing.about);
        stopTyping();
        back?.handle.focus();
      } else if (!$("look").hidden) {
        showLook(false);
        $("more").focus();
      } else if (view?.trial) act({ do: "undo" });
      else if (writes(document.activeElement)) document.activeElement.blur();
      else if (picked) pickOut(null);
      else invoke("canvas_close");
      return;
    }
    // Ctrl and a number opens that board.
    if ((event.ctrlKey || event.metaKey) && !event.altKey && /^[1-9]$/.test(event.key)) {
      const board = view?.boards[Number(event.key) - 1];
      if (board && view.boards.length > 1) {
        event.preventDefault();
        act({ do: "board", name: board.name });
      }
      return;
    }
    // Enter on a card's title is for changing it.
    const card = event.key === "Enter" && document.activeElement?.closest?.(".handle");
    if (card && picked) {
      event.preventDefault();
      typeAt(null, { about: picked });
      return;
    }
    // A letter typed on nothing in particular begins a line; it lands there
    // because the line has the focus before the letter arrives.
    const letter = event.key.length === 1 && event.key !== " ";
    if (!letter || event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return;
    if (writes(document.activeElement) || document.activeElement?.matches?.("select")) return;
    if (!$("ask").hidden || !menu.hidden || !eventMenu.hidden) return;
    typeAt(null, { about: picked });
  });

  // ───────────── the window ─────────────

  $("close").addEventListener("click", () => invoke("canvas_close"));

  let pinned = false;
  const pin = $("pin");
  invoke("sheet_pin_kind")
    .then((kind) => {
      pin.hidden = kind === "none";
      pin.title = kind === "workspaces" ? "Keep in front and on every workspace" : "Keep in front";
    })
    .catch(() => {});
  pin.addEventListener("click", async () => {
    try {
      await invoke("canvas_pin", { on: !pinned });
      pinned = !pinned;
      pin.setAttribute("aria-pressed", pinned);
    } catch (error) {
      say(String(error), "trouble");
    }
  });

  // In a tile the page fills its window, and the desktop does the resizing.
  async function fillTile() {
    const { tiled } = await invoke("canvas_tile").catch(() => ({ tiled: false }));
    root.classList.toggle("tiled", tiled);
    if (tiled) unpinned();
  }
  function unpinned() {
    pinned = false;
    pin.setAttribute("aria-pressed", false);
  }
  let asking = null;
  for (const event of ["resize", "focus"]) {
    window.addEventListener(event, () => {
      clearTimeout(asking);
      asking = setTimeout(fillTile, 60);
    });
  }
  // The window was put up anew, as it is when the setting changes.
  listen("canvas-window", () => {
    unpinned();
    fillTile();
  });
  fillTile();
  // The desktop may not have placed the window yet.
  setTimeout(fillTile, 600);

  // The window's top left corner stays put while it is resized, so the
  // pointer's place in the page is the new size. One request at a time.
  for (const edge of document.querySelectorAll(".edge")) {
    edge.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      event.preventDefault();
      edge.setPointerCapture(event.pointerId);
      const wide = !edge.classList.contains("bottom");
      const high = !edge.classList.contains("right");
      const from = { w: window.innerWidth, h: window.innerHeight };
      const by = { x: from.w - event.clientX, y: from.h - event.clientY };
      let busy = false;
      let next = null;
      const send = (size, done) => {
        if (busy && !done) {
          next = size;
          return;
        }
        busy = true;
        invoke("canvas_resize", { size, done })
          .catch((error) => console.error("canvas_resize", error))
          .finally(() => {
            busy = false;
            const waiting = next;
            next = null;
            if (waiting) send(waiting, false);
          });
      };
      const at = (e) => ({
        width: wide ? Math.round(e.clientX + by.x) : from.w,
        height: high ? Math.round(e.clientY + by.y) : from.h,
      });
      let last = null;
      const follow = (e) => send((last = at(e)), false);
      edge.addEventListener("pointermove", follow);
      edge.addEventListener("lostpointercapture", () => {
        edge.removeEventListener("pointermove", follow);
        next = null;
        if (last) send(last, true);
      }, { once: true });
    });
  }
  document.querySelector(".edge.corner").addEventListener("dblclick", () =>
    invoke("canvas_resize", { size: null, done: true }),
  );

  // ───────────── links ─────────────

  let asked = null;
  let back = null;
  const note = window.AlwaysBotMarkdown.noteOpener(invoke, (why) => say(why, "trouble"));
  function askLink(url) {
    if (note.accepts(url)) return note(url);
    asked = url;
    back = document.activeElement;
    $("ask-url").textContent = url;
    $("ask").hidden = false;
    $("ask-no").focus();
    return null;
  }
  askLink.accepts = (url) => note.accepts(url) || /^https?:\/\//i.test(url);
  function closeAsk() {
    $("ask").hidden = true;
    asked = null;
    back?.focus?.();
  }
  $("ask-no").addEventListener("click", closeAsk);
  $("ask-yes").addEventListener("click", () => {
    invoke("sheet_open_link", { url: asked }).catch((error) => say(String(error), "trouble"));
    closeAsk();
  });

  // ───────────── start ─────────────

  let measured = null;
  function measure() {
    clearTimeout(measured);
    measured = setTimeout(() => act({ do: "room", room: room() }), 120);
    flow();
  }
  new ResizeObserver(measure).observe(desk);

  desktop = root.dataset.theme ?? "dark";
  flow();
  act({ do: "room", room: room() })
    .then(() => invoke("canvas_now"))
    .then((now) => {
      view = now;
      draw();
      desk.focus({ preventScroll: true });
    })
    .catch((error) => say(String(error), "trouble"));
})();
