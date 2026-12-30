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
      const count = sheets === 1 ? "1 sheet" : `${sheets} sheets`;
      tab.title = open
        ? `${name}, ${count}. Click to rename or remove it`
        : `Open ${name}, ${count}. Drop a sheet here to move it`;
      tab.addEventListener("click", () => {
        if (!open) {
          showBoard(null);
          act({ do: "board", name });
        } else showBoard(naming === name ? null : name, tab);
      });
      return tab;
    });
    const add = el("button", "add-board", "+");
    add.type = "button";
    add.title = "Add a board, such as one for work";
    add.setAttribute("aria-label", "Add a board");
    add.addEventListener("click", () => showBoard(naming === "" ? null : "", add));
    tabs.replaceChildren(...all, add);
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
      $("board-remove").textContent = `Remove with ${sheets === 1 ? "its sheet" : `its ${sheets} sheets`}?`;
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
    if (naming !== null && !event.target.closest("#board, #boards")) showBoard(null);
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
    if (narrow() || sheet.rolled) return;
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
      act({ do: "settle", id: sheet.id, w: wide, h: Math.min(Math.max(h, MIN.h), most) });
      return;
    }
    const { place } = sheet;
    // Only for now, in a window too small for its own place.
    if (sheet.elsewhere) return;
    // These places are for a window that has changed since.
    if (Math.abs(view.room.w - room().w) > 1 || Math.abs(view.room.h - room().h) > 1) return;
    if (sheet.sized || sheet.pinned || nodes.dragging) return;
    if (sheet.busy || sheet.waiting || sheet.item?.asks) return;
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
    const h = Math.min(Math.max(Math.min(natural(nodes, place.w), free), MIN.h), most);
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
    const roll = button("▁", "Roll it up", () => act({ do: "roll", id }));
    const close = button("✕", "Close (it can be brought back)", () => act({ do: "close", id }));
    const shaping = button("✎", "Change this item", () => {
      nodes.shaping = !nodes.shaping;
      drawShape(current(id), nodes);
      settle(current(id), nodes);
      if (nodes.shaping) nodes.shape.querySelector("input")?.focus();
    });
    bar.append(title, shaping, pin, roll, close);
    const shape = el("section", "shape");
    shape.setAttribute("aria-label", "Change this item");
    const verdict = el("div", "verdict");

    const page = el("div", "page");
    const body = el("div", "body");
    page.append(body);
    const foot = el("footer");
    const origin = el("span", "origin");
    const asking = button("Ask about this", "Ask the bot about this sheet", () => toChat(id));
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
    node.append(bar, shape, page, verdict, foot, grip);

    const nodes = {
      node, page, shape, shaping: false, pencil: shaping, verdict, handle, pin, origin, asking, again, open, copy, save, keep,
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
    node.addEventListener("pointerdown", () => {
      if (view.front !== id) act({ do: "raise", id });
    }, true);
    drag(nodes, bar, (place, dx, dy) => ({ ...place, x: place.x + dx, y: place.y + dy }), id, true);
    drag(nodes, grip, (place, dx, dy) => ({
      ...place,
      w: Math.max(place.w + dx, MIN.w),
      h: Math.max(place.h + dy, MIN.h),
    }), id);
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
    drawShape(sheet, nodes);
    if (sheet.busy && atEnd) page.scrollTop = page.scrollHeight;
    // Whole now, it is read from its beginning.
    if (nodes.coming && !sheet.busy && atEnd) page.scrollTop = 0;
    nodes.coming = sheet.busy;
    if (sheet.place) nodes.asked = false;
    if (sheet.place && !nodes.dragging) lay(nodes, sheet.place);
    node.classList.toggle("unplaced", !sheet.place);
    settle(sheet, nodes);
  }

  // ───────────── an item's own panel ─────────────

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
    const key = JSON.stringify([item?.asks, item?.changed, sheet.busy]);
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
      verdict.append(
        press("Allow", () => act({ do: "allow", id }), "main"),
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

  function drawShape(sheet, nodes) {
    if (!sheet) return;
    drawVerdict(sheet, nodes);
    const { item, id } = sheet;
    const { shape, pencil } = nodes;
    pencil.hidden = !item || Boolean(item.asks);
    const on = nodes.shaping && !pencil.hidden;
    pencil.setAttribute("aria-expanded", on);
    shape.hidden = !on;
    const recipe = { sort: "", show: 0, ...sheet.origin.item };
    const sorted = recipe.order || recipe.sort;
    const key = on ? JSON.stringify([item, sorted, recipe.show, recipe.tabs, recipe.search, sheet.busy]) : "";
    if (nodes.shapeKey === key) return;
    nodes.shapeKey = key;
    if (!on) {
      shape.replaceChildren();
      return;
    }
    const pick = (set, to) => act({ do: "shape", id, pick: { set, to } });
    // Built again with every change, it keeps what is typed and the focus.
    const typed = shape.querySelector("input")?.value ?? "";
    const focus = shape.contains(document.activeElement) ? document.activeElement.dataset.set : null;
    const form = el("form");
    const input = el("input");
    input.type = "text";
    input.value = typed;
    input.maxLength = 500;
    input.dataset.set = "words";
    input.placeholder = "Say what to change, like “sort by value”";
    input.setAttribute("aria-label", "What to change");
    const go = el("button", "main", "Change");
    go.disabled = sheet.busy;
    form.append(input, go);
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const text = input.value.trim();
      if (!text) return;
      try {
        await invoke("canvas_shape", { id, text });
        const box = nodes.shape.querySelector("input");
        if (box) box.value = "";
      } catch (error) {
        say(String(error), "trouble");
      }
    });
    const rows = [form];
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
    choices.append(...rows.slice(1));
    shape.replaceChildren(form, choices);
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
    $("empty").hidden = view.sheets.length > 0;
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
    $("look-open").setAttribute("aria-expanded", on);
    if (on) drawLook();
  }
  $("look-open").addEventListener("click", () => showLook($("look").hidden));

  // ───────────── the box for adding a sheet ─────────────

  const PUT = [
    ["My day", { do: "show", topics: ["day"] }],
    ["This computer", { do: "show", topics: ["computer"] }],
    ["Reminders", { do: "show", topics: ["reminders"] }],
    ["Watches", { do: "show", topics: ["watches"] }],
    ["What you did", { do: "show", topics: ["activity"] }],
    ["A note", { do: "notes" }],
    ["A list", { do: "list" }],
  ];
  $("starters").append(
    ...[0, 1, 2, 5, 6].map((n) => {
      const button = el("button", "", PUT[n][0]);
      button.type = "button";
      button.addEventListener("click", () => act(PUT[n][1]));
      return button;
    }),
  );

  // A question about a sheet is asked in the bot's chat.
  function toChat(id, text = "", event = null) {
    invoke("canvas_to_chat", { id, text, event }).catch((error) => say(String(error), "trouble"));
  }

  // Fills the box with the start of a request, for the user to finish.
  function begin(text) {
    words.value = text;
    words.focus();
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

  const menu = $("menu");
  async function showMenu(on) {
    const offers = on && (await invoke("canvas_offers").catch(() => ({ place: false, tools: [] })));
    menu.hidden = !on;
    $("pick").setAttribute("aria-expanded", on);
    if (!on) return;
    const live = (feed) => ({ do: "live", feed });
    const items = [
      ...PUT,
      ["Weather", offers.place ? live({ kind: "weather" }) : () => begin("Weather in ")],
      ["GitHub issues…", () => begin("Issues from ")],
      offers.journal
        ? ["This computer's log", live({ kind: "log" })]
        : ["A log file…", () => begin("Show the log ~/")],
      ...(offers.music ? [["Music player", live({ kind: "music" })]] : []),
      ["Timer", live({ kind: "timer" })],
      ["Controls", live({ kind: "controls" })],
      ["Copies and downloads", live({ kind: "clips" })],
      ["World clock", live({ kind: "clock" })],
      ["News", live({ kind: "news" })],
      ["Builds…", () => begin("Builds from ")],
      ...(offers.home ? [["Home", live({ kind: "home" })]] : []),
      ...(offers.agents ? [["Agents", live({ kind: "agents" })]] : []),
      ...offers.tools.map((tool) => [tool.label, live(tool.feed)]),
    ];
    if (view?.closed) {
      items.push([view.closed_board ? "The last removed board" : "The last closed sheet", { do: "back" }]);
    }
    items.push(["Your own"], ["Make an item…", () => begin("Make me a card with ")]);
    for (const name of offers.items ?? []) items.push([name, { do: "item", name, kept: true }]);
    items.push(["An item from a file…", () => $("item-file").click()], ["To start from"]);
    for (const name of offers.ready ?? []) items.push([name, { do: "item", name, kept: false }]);
    menu.replaceChildren(
      ...items.map(([name, deed]) => {
        if (!deed) return el("p", "group", name);
        const button = el("button", "", name);
        button.type = "button";
        button.setAttribute("role", "menuitem");
        button.addEventListener("click", () => {
          showMenu(false);
          if (typeof deed === "function") deed();
          else act(deed);
        });
        return button;
      }),
    );
    menu.firstChild.focus();
  }
  $("pick").addEventListener("click", () => showMenu(menu.hidden));
  menu.addEventListener("keydown", (event) => {
    const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!by) return;
    event.preventDefault();
    const all = [...menu.querySelectorAll("button")];
    const next = all.indexOf(document.activeElement) + by;
    all[(next + all.length) % all.length].focus();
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
  $("tidy").addEventListener("click", () => act({ do: "tidy" }));
  $("stop").addEventListener("click", () => invoke("cancel"));

  $("add-bar").addEventListener("submit", async (event) => {
    event.preventDefault();
    const text = words.value.trim();
    if (!text) return;
    try {
      say("");
      const said = await invoke("canvas_say", { text, busy });
      words.value = "";
      alone = said.alone;
      if (said.line) say(said.line);
    } catch (error) {
      say(String(error), "trouble");
    }
  });

  const writes = (node) => node?.matches?.("input:not([type=checkbox], [type=radio]), textarea");
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      if (!eventMenu.hidden) hideEventMenu(true);
      else if (!$("ask").hidden) closeAsk();
      else if (!menu.hidden) {
        showMenu(false);
        $("pick").focus();
      } else if (naming !== null) {
        showBoard(null);
        words.focus();
      } else if (!$("look").hidden) {
        showLook(false);
        $("look-open").focus();
      } else if (view?.trial) act({ do: "undo" });
      else if (writes(document.activeElement)) document.activeElement.blur();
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
    // A letter typed on nothing in particular is for the box; it lands
    // there because the box has the focus before the letter arrives.
    const letter = event.key.length === 1 && event.key !== " ";
    if (!letter || event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return;
    if (writes(document.activeElement) || !$("ask").hidden || !menu.hidden || !eventMenu.hidden) return;
    words.focus();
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
      words.focus();
    })
    .catch((error) => say(String(error), "trouble"));
})();
