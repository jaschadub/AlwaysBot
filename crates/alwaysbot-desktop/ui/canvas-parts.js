// The parts a sheet on the canvas is made of: text, tables, checklists,
// meters, lines over time and so on. Each part is built once and then
// updated in place, so that fresh numbers or more of an answer never take
// the user's cursor, sorting or place in a table away.
//
// Everything shown is set as text; nothing from a sheet is ever markup.
//
// window.AlwaysBotParts.body(root, tools) returns { update(sheet) }.
// `tools` is what a part may do: tick, add, remove, write, pick, link, ask.

(() => {
  "use strict";

  const SVG = "http://www.w3.org/2000/svg";

  const el = (tag, className, text) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  };
  const svg = (tag, attributes) => {
    const node = document.createElementNS(SVG, tag);
    for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
    return node;
  };
  const set = (node, text) => {
    if (node.textContent !== text) node.textContent = text;
  };

  // The same writing as `compose::written` in Rust.
  function written(value, unit) {
    const sign = value < 0 ? "-" : "";
    const n = Math.abs(value);
    const least = unit === "usd" && !Number.isInteger(n) ? 2 : 0;
    const text = n.toLocaleString("en-US", {
      minimumFractionDigits: least,
      maximumFractionDigits: 2,
    });
    const after = { pct: "%", ms: " ms", gib: " GiB", seconds: " s" }[unit] ?? "";
    return `${sign}${unit === "usd" ? "$" : ""}${text}${after}`;
  }

  // The number a table cell holds, for sorting: "$1,200", "42 %", and
  // "900 MB" below "1.5 GB".
  const SCALE = { k: 1e3, M: 1e6, G: 1e9, T: 1e12, P: 1e15 };
  function numeric(cell) {
    const match = /^([-\u2212]?)[^\d-]{0,2}(-?[\d,]*\.?\d+)\s*([^\d\s]{0,8})$/.exec(cell.trim());
    const value = match ? Number.parseFloat(match[2].replaceAll(",", "")) : Number.NaN;
    if (Number.isNaN(value)) return null;
    const size = /^([kKMGTP])(i?[Bb])?$/.exec(match[3])?.[1];
    return (match[1] ? -value : value) * (SCALE[size === "K" ? "k" : size] ?? 1);
  }

  // ───────────── one builder for each kind ─────────────
  // Each returns { node, update(slot, sheet) }.

  const builders = {
    Text(id, tools) {
      const node = el("div", "text");
      let shown = null;
      return {
        node,
        update(slot, sheet) {
          if (shown === slot.text) return;
          shown = slot.text;
          // Only the bot writes Markdown; a program's words are shown as
          // they are.
          if (sheet.origin.from === "bot") {
            node.classList.add("prose");
            window.AlwaysBotMarkdown.render(node, slot.text, tools.link, {
              code: { copy: tools.copy },
            });
          } else {
            set(node, slot.text);
          }
        },
      };
    },

    Metric() {
      const node = el("p", "metric");
      return {
        node,
        update(slot) {
          const words = { positive: "▲ good", caution: "▲ watch", negative: "▲ bad" }[slot.tone];
          node.replaceChildren(el("strong", "", written(slot.value, slot.unit)));
          if (words) node.append(el("span", `tone ${slot.tone}`, words));
        },
      };
    },

    Rows() {
      const node = el("dl", "rows");
      return {
        node,
        update(slot) {
          while (node.children.length > slot.items.length) node.lastChild.remove();
          slot.items.forEach((item, n) => {
            let row = node.children[n];
            if (!row) {
              row = el("div");
              row.append(el("dt"), el("dd"));
              node.append(row);
            }
            set(row.children[0], item.label);
            set(row.children[1], item.value);
          });
        },
      };
    },

    Meters() {
      const node = el("ul", "meters");
      return {
        node,
        update(slot) {
          while (node.children.length > slot.items.length) node.lastChild.remove();
          slot.items.forEach((item, n) => {
            let row = node.children[n];
            if (!row) {
              row = el("li");
              const track = el("span", "track");
              track.append(el("span", "fill"));
              row.append(el("span", "name"), el("span", "value"), track);
              node.append(row);
            }
            set(row.children[0], item.label);
            set(row.children[1], written(item.percent, "pct"));
            row.querySelector(".fill").style.width = `${item.percent}%`;
          });
        },
      };
    },

    Chart() {
      const node = el("div", "chart");
      let shown = "";
      return {
        node,
        update(slot, sheet, label) {
          const key = JSON.stringify([slot, label]);
          if (key === shown) return;
          shown = key;
          node.replaceChildren(slot.shape === "pie" ? pie(slot, label) : bars(slot));
        },
      };
    },

    Trend: trend,
    Table: table,
    Log: log,
    Weather: weather,
    Music: music,
    Panel: panel,
    // canvas-pieces.js is there by the time a sheet is drawn.
    Piece: (id, tools) => window.AlwaysBotPieces.build(id, tools),
    Checklist: checklist,

    Notes(id, tools) {
      const node = el("textarea", "notes");
      node.placeholder = "Write here. It is kept as you type.";
      node.rows = 5;
      let timer = null;
      const save = () => {
        clearTimeout(timer);
        if (timer === null) return;
        timer = null;
        tools.write(id, node.value);
      };
      node.addEventListener("input", () => {
        clearTimeout(timer);
        timer = setTimeout(save, 500);
      });
      node.addEventListener("blur", save);
      window.addEventListener("pagehide", save);
      return {
        node,
        update(slot, sheet, label) {
          node.setAttribute("aria-label", label);
          // Never under the user's hands.
          if (timer !== null || document.activeElement === node) return;
          const text = sheet.edits?.notes?.[id] ?? slot.initial;
          if (node.value !== text) node.value = text;
        },
      };
    },

    Playlist() {
      const node = el("ol", "playlist");
      return {
        node,
        update(slot) {
          node.replaceChildren(
            ...slot.tracks.map((track) => {
              const item = el("li");
              item.append(el("strong", "", track.title), el("span", "", track.artist));
              return item;
            }),
          );
        },
      };
    },

    Evidence() {
      const node = el("div", "evidence");
      const list = el("ul");
      node.append(list, el("p", "faint", "Named by the program that made this sheet; I did not check them."));
      return {
        node,
        update(slot) {
          list.replaceChildren(...slot.items.map((item) => el("li", "", item.label)));
        },
      };
    },

    Choice(id, tools) {
      const node = el("div", "choice");
      node.setAttribute("role", "radiogroup");
      return {
        node,
        update(slot, sheet, label) {
          node.setAttribute("aria-label", label);
          const picked = sheet.edits?.picks?.[id] ?? slot.selected;
          const key = JSON.stringify([slot.items, picked]);
          if (node.dataset.key === key) return;
          node.dataset.key = key;
          node.replaceChildren(
            ...slot.items.map((item) => {
              const option = el("label");
              const input = el("input");
              input.type = "radio";
              input.name = `${sheet.id}-${id}`;
              input.checked = item.key === picked;
              input.addEventListener("change", () => tools.pick(id, item.key));
              option.append(input, el("span", "", item.label));
              return option;
            }),
          );
        },
      };
    },
  };

  // The names and numbers stand beside the pie, so no slice is told by its
  // color alone.
  const SLICES = 8;
  function pie({ points, unit }, label) {
    const sum = points.reduce((all, point) => all + point.value, 0);
    let slices = [...points].sort((a, b) => b.value - a.value);
    if (slices.length > SLICES) {
      const rest = slices.slice(SLICES - 1);
      const value = rest.reduce((all, point) => all + point.value, 0);
      slices = [...slices.slice(0, SLICES - 1), { label: `${rest.length} others`, value, muted: true }];
    }
    // Shares that leave something out show how much.
    const whole = unit === "pct" ? Math.max(sum, 100) : sum;
    if (whole - sum > 1) slices.push({ label: "Not listed", value: whole - sum, muted: true });
    const round = svg("svg", { viewBox: "-52 -52 104 104", role: "img", "aria-label": label });
    const key = el("ul");
    const at = (turn) => {
      const angle = (turn - 0.25) * 2 * Math.PI;
      return `${(50 * Math.cos(angle)).toFixed(3)} ${(50 * Math.sin(angle)).toFixed(3)}`;
    };
    let from = 0;
    slices.forEach((slice, n) => {
      const share = slice.value / whole;
      const kind = slice.muted ? "slice muted" : `slice s${n + 1}`;
      const percent = `${(share * 100).toFixed(share < 0.0995 ? 1 : 0)}%`;
      const said = unit === "pct" ? written(Math.round(slice.value * 100) / 100, unit) : written(slice.value, unit);
      if (share > 0) {
        const path =
          share > 0.9999
            ? svg("circle", { r: 50, class: kind })
            : svg("path", {
                d: `M0 0L${at(from)}A50 50 0 ${share > 0.5 ? 1 : 0} 1 ${at(from + share)}Z`,
                class: kind,
              });
        const tip = svg("title", {});
        tip.textContent = `${slice.label}: ${said}${unit === "pct" ? "" : ` (${percent})`}`;
        path.append(tip);
        round.append(path);
      }
      from += share;
      const row = el("li");
      row.append(el("span", `${kind} dot`), el("span", "name", slice.label), el("span", "value", said));
      if (unit !== "pct") row.append(el("span", "faint", percent));
      key.append(row);
    });
    const node = el("div", "pie");
    node.append(round, key);
    return node;
  }

  // One measure, so one color; the longest bar is the largest number.
  function bars({ points, unit }) {
    const node = el("ul", "meters");
    const top = Math.max(unit === "pct" ? 100 : 0, ...points.map((point) => point.value));
    for (const point of points) {
      const row = el("li");
      const track = el("span", "track");
      const fill = el("span", "fill");
      fill.style.width = `${top ? (point.value / top) * 100 : 0}%`;
      track.append(fill);
      row.append(el("span", "name", point.label), el("span", "value", written(point.value, unit)), track);
      node.append(row);
    }
    return node;
  }

  // A line over time. One series, so no legend: its label names it, the
  // ends are labeled, and the pointer or the arrow keys read any point.
  // "Numbers" shows the same as a table.
  function trend(id) {
    const node = el("div", "trend");
    const read = el("p", "read");
    const plot = el("div", "plot");
    plot.tabIndex = 0;
    plot.setAttribute("role", "img");
    const picture = svg("svg", { preserveAspectRatio: "none", viewBox: "0 0 100 100" });
    const area = svg("path", { class: "area" });
    const line = svg("path", { class: "line", "vector-effect": "non-scaling-stroke" });
    picture.append(area, line);
    const dot = el("span", "dot");
    const rule = el("span", "rule");
    const high = el("span", "high");
    const low = el("span", "low");
    plot.append(picture, rule, dot, high, low);
    const ends = el("p", "ends");
    ends.append(el("span"), el("span"));
    const numbers = el("details");
    numbers.append(el("summary", "", "Numbers"), el("table"));
    node.append(read, plot, ends, numbers);

    let slot = null;
    let at = null;
    let scale = [0, 1];

    const place = (n) => {
      const { points } = slot;
      const share = (points[n].value - scale[0]) / (scale[1] - scale[0]);
      return [points.length < 2 ? 0 : (n / (points.length - 1)) * 100, 96 - share * 92];
    };
    function show() {
      const n = Math.min(at ?? slot.points.length - 1, slot.points.length - 1);
      const [x, y] = place(n);
      for (const mark of [dot, rule]) mark.style.left = `${x}%`;
      dot.style.top = `${y}%`;
      rule.hidden = at === null;
      const point = slot.points[n];
      read.replaceChildren(
        el("strong", "", written(point.value, slot.unit)),
        el("span", "faint", ` ${point.label}`),
      );
    }
    function rows() {
      if (!numbers.open) return;
      numbers.lastChild.replaceChildren(
        ...slot.points.map((point) => {
          const row = el("tr");
          row.append(el("td", "", point.label), el("td", "num", written(point.value, slot.unit)));
          return row;
        }),
      );
    }
    numbers.addEventListener("toggle", rows);
    plot.addEventListener("pointermove", (event) => {
      const box = plot.getBoundingClientRect();
      const share = Math.min(Math.max((event.clientX - box.left) / box.width, 0), 1);
      at = Math.round(share * (slot.points.length - 1));
      show();
    });
    for (const gone of ["pointerleave", "blur"]) {
      plot.addEventListener(gone, () => {
        at = null;
        show();
      });
    }
    plot.addEventListener("keydown", (event) => {
      const by = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
      if (!by) return;
      event.preventDefault();
      const last = slot.points.length - 1;
      at = Math.min(Math.max((at ?? last) + by, 0), last);
      show();
    });

    return {
      node,
      update(next, sheet, label) {
        slot = next;
        const values = slot.points.map((point) => point.value);
        let least = Math.min(...values);
        let most = Math.max(...values);
        const [first, last] = [slot.points[0], slot.points.at(-1)];
        set(high, written(most, slot.unit));
        // Shares are drawn from 0 to 100, so a quiet line looks quiet.
        if (slot.unit === "pct" && least >= 0 && most <= 100) {
          [least, most] = [0, 100];
          set(high, "100%");
        } else if (least > 0 && least < most * 0.6) {
          least = 0;
        }
        if (least === most) [least, most] = [least - 1, most + 1];
        scale = [least, most];
        set(low, written(least, slot.unit));
        const path = values
          .map((_, n) => place(n).map((c) => c.toFixed(2)).join(" "))
          .join(" L ");
        line.setAttribute("d", `M ${path}`);
        area.setAttribute("d", `M 0 100 L ${path} L 100 100 Z`);
        set(ends.children[0], first.label);
        set(ends.children[1], last.label);
        plot.setAttribute(
          "aria-label",
          `${label}: from ${written(first.value, slot.unit)} (${first.label}) to ` +
            `${written(last.value, slot.unit)} (${last.label}). Arrow keys read each point.`,
        );
        show();
        rows();
      },
    };
  }

  // What is searched for is not a sentence: a Mac would correct it when the
  // box loses the focus, and the click that took it would miss.
  function asTyped(input) {
    for (const name of ["autocomplete", "autocorrect", "autocapitalize"]) input.setAttribute(name, "off");
    input.spellcheck = false;
  }

  // Click a heading to sort by it; a longer table can be searched. The order
  // is kept with the sheet as "2" or "2 down", by the column's number.
  function table(id, tools) {
    const node = el("div", "table");
    const find = el("input", "find");
    find.type = "search";
    asTyped(find);
    find.placeholder = "Find in this table";
    find.setAttribute("aria-label", "Find in this table");
    const scroll = el("div", "scroll");
    const grid = el("table");
    const head = el("thead");
    const body = el("tbody");
    const none = el("p", "faint", "Nothing matches.");
    grid.append(head, body);
    scroll.append(grid);
    node.append(find, scroll, none);

    let slot = null;
    let by = null; // { column, down }
    let seen = "";

    function draw() {
      const words = find.value.trim().toLowerCase();
      const numbers = slot.columns.map((_, c) => {
        const cells = slot.rows.map((row) => row[c]).filter((cell) => cell.trim());
        return cells.length > 0 && cells.every((cell) => numeric(cell) !== null);
      });
      let rows = slot.rows;
      if (words) rows = rows.filter((row) => row.some((cell) => cell.toLowerCase().includes(words)));
      if (by && by.column < slot.columns.length) {
        const c = by.column;
        const order = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
        rows = [...rows].sort((a, b) => {
          const blank = Number(!a[c].trim()) - Number(!b[c].trim());
          if (blank) return blank;
          const way = numbers[c] ? numeric(a[c]) - numeric(b[c]) : order.compare(a[c], b[c]);
          return by.down ? -way : way;
        });
      }
      const top = el("tr");
      slot.columns.forEach((name, c) => {
        const cell = el("th", numbers[c] ? "num" : "");
        cell.scope = "col";
        const button = el("button", "", name);
        button.type = "button";
        button.title = "Sort by this";
        const way = by?.column === c ? (by.down ? "descending" : "ascending") : "none";
        cell.setAttribute("aria-sort", way);
        button.addEventListener("click", () => {
          // Up, down, then as it came.
          if (by?.column !== c) by = { column: c, down: false };
          else if (!by.down) by = { column: c, down: true };
          else by = null;
          tools.pick(id, by ? `${by.column}${by.down ? " down" : ""}` : "");
          draw();
          head.querySelectorAll("button")[c]?.focus();
        });
        cell.append(button);
        top.append(cell);
      });
      head.replaceChildren(top);
      body.replaceChildren(
        ...rows.map((row) => {
          const line = el("tr");
          row.forEach((text, c) => {
            // A name or a date is read whole or not at all.
            const whole = text.length <= 18 && c < row.length - 1;
            line.append(el("td", numbers[c] ? "num" : whole ? "whole" : "", text));
          });
          return line;
        }),
      );
      none.hidden = rows.length > 0 || !words;
    }
    find.addEventListener("input", draw);
    return {
      node,
      update(next, sheet) {
        const key = JSON.stringify(next);
        if (key === seen) return;
        const kept = !seen && /^(\d+)( down)?$/.exec(sheet.edits?.picks?.[id] ?? "");
        if (kept) by = { column: Number(kept[1]), down: Boolean(kept[2]) };
        seen = key;
        slot = next;
        find.hidden = slot.rows.length < 8;
        draw();
      },
    };
  }

  // Events, newest first, under their days. How bad one is shows as a word
  // and a mark, not by color alone; a long one opens when it is pressed.
  function log(id, tools) {
    const node = el("div", "log");
    const bar = el("div", "sift");
    const trouble = el("button");
    trouble.type = "button";
    const find = el("input", "find");
    find.type = "search";
    asTyped(find);
    find.placeholder = "Find in this list";
    find.setAttribute("aria-label", "Find in this list");
    bar.append(find, trouble);
    const list = el("div", "events");
    const none = el("p", "faint");
    node.append(bar, list, none);

    let events = [];
    let only = false;
    let seen = "";
    const opened = new Set();
    const bad = (event) => event.level === "error" || event.level === "warning";
    const keyOf = (event) => JSON.stringify([event.day, event.time, event.source, event.text]);

    // An event as one line of text. "Today" says nothing once it is copied.
    function asText({ day, time, source, level, text }) {
      const back = { Today: 0, Yesterday: 1 }[day];
      let date = day;
      if (back !== undefined) {
        const then = new Date();
        then.setDate(then.getDate() - back);
        date = then.toLocaleDateString("en-US", { month: "long", day: "numeric" });
      }
      const how = level === "error" ? "Error" : level === "warning" ? "Warning" : "";
      const head = [date, time, source, how].filter(Boolean).join(" ");
      return head ? `${head}: ${text}` : text;
    }
    // What can be done with one event, as buttons under an open one and in
    // the menu of a right-click.
    function deeds(event, selected = "") {
      const all = [
        [selected ? "Copy selection" : "Copy", () => tools.copyEvent(selected || asText(event))],
      ];
      if (tools.mayAskEvent()) all.push(["Ask about this", () => tools.askEvent(asText(event))]);
      return all;
    }

    function draw() {
      const words = find.value.trim().toLowerCase();
      const troubles = events.filter(bad).length;
      trouble.hidden = !troubles && !only;
      trouble.textContent = `Problems ${troubles}`;
      trouble.setAttribute("aria-pressed", only);
      const shown = events.filter(
        (event) =>
          (!only || bad(event)) &&
          (!words || `${event.source} ${event.text}`.toLowerCase().includes(words)),
      );
      const active = list.contains(document.activeElement) ? document.activeElement : null;
      const at = active && [active.dataset.key, active.dataset.deed];
      const out = [];
      let day = null;
      let lines = null;
      for (const event of shown) {
        if (event.day !== day || !lines) {
          day = event.day;
          if (day) out.push(el("h4", "", day));
          lines = el("ol");
          out.push(lines);
        }
        const key = keyOf(event);
        const item = el("li", event.level);
        const line = el("button");
        line.type = "button";
        line.dataset.key = key;
        line.setAttribute("aria-expanded", opened.has(key));
        line.addEventListener("click", () => {
          // Selecting some of the text is not a press.
          if (String(window.getSelection())) return;
          const open = !opened.has(key);
          if (open) opened.add(key);
          else opened.delete(key);
          line.setAttribute("aria-expanded", open);
          acts.hidden = !open;
        });
        const acts = el("div", "acts");
        acts.hidden = !opened.has(key);
        for (const [name, deed] of deeds(event)) {
          const button = el("button", "", name);
          button.type = "button";
          button.dataset.key = key;
          button.dataset.deed = name;
          button.addEventListener("click", () => deed());
          acts.append(button);
        }
        item.addEventListener("contextmenu", (press) => {
          press.preventDefault();
          const picked = window.getSelection();
          const inside = picked && !picked.isCollapsed && item.contains(picked.anchorNode);
          tools.menu(press, line, deeds(event, inside ? String(picked) : ""));
        });
        line.addEventListener("keydown", (press) => {
          const copies = (press.ctrlKey || press.metaKey) && press.key.toLowerCase() === "c";
          if (copies && !press.shiftKey && !String(window.getSelection())) {
            press.preventDefault();
            tools.copyEvent(asText(event));
          } else if (press.key === "ContextMenu" || (press.shiftKey && press.key === "F10")) {
            press.preventDefault();
            tools.menu(null, line, deeds(event));
          }
        });
        const top = el("span", "top");
        if (event.time) top.append(el("time", "", event.time));
        if (event.source) top.append(el("span", "source", event.source));
        if (bad(event)) top.append(el("strong", "", event.level === "error" ? "Error" : "Warning"));
        if (event.times > 1) top.append(el("span", "times", `×${event.times}`));
        line.append(top, el("span", "what", event.text));
        item.append(line, acts);
        lines.append(item);
      }
      list.replaceChildren(...out);
      if (at) {
        const same = (one) => one.dataset.key === at[0] && one.dataset.deed === at[1];
        [...list.querySelectorAll("button")].find(same)?.focus();
      }
      none.hidden = shown.length > 0;
      none.textContent = only && !words ? "No problems." : "Nothing matches.";
    }
    trouble.addEventListener("click", () => {
      only = !only;
      draw();
    });
    find.addEventListener("input", draw);
    return {
      node,
      update(next) {
        const key = JSON.stringify(next);
        if (key === seen) return;
        seen = key;
        events = next.events;
        const now = new Set(events.map(keyOf));
        for (const old of opened) if (!now.has(old)) opened.delete(old);
        bar.hidden = events.length < 5 && !events.some(bad);
        draw();
      },
    };
  }

  function checklist(id, tools) {
    const node = el("div", "checklist");
    const count = el("p", "faint count");
    const list = el("ul");
    const form = el("form");
    const input = el("input");
    input.type = "text";
    input.maxLength = 200;
    input.placeholder = "Add a line";
    input.setAttribute("aria-label", "Add a line");
    form.append(input);
    let adding = false;
    let had = 0;
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      const label = input.value.trim();
      if (!label) return;
      input.value = "";
      adding = true;
      tools.add(id, label);
    });
    node.append(count, list, form);
    const rows = new Map();
    return {
      node,
      update(slot, sheet) {
        const ticks = sheet.edits?.checks?.[id] ?? {};
        const own = (sheet.edits?.added?.[id] ?? []).map((item) => ({ ...item, own: true }));
        const items = [...slot.items, ...own];
        const wanted = new Set(items.map((item) => item.key));
        for (const [key, row] of rows) {
          if (wanted.has(key)) continue;
          row.remove();
          rows.delete(key);
        }
        let done = 0;
        items.forEach((item, n) => {
          let row = rows.get(item.key);
          if (!row) {
            row = el("li");
            const label = el("label");
            const box = el("input");
            box.type = "checkbox";
            box.addEventListener("change", () => tools.tick(id, item.key, box.checked));
            label.append(box, el("span"));
            row.append(label);
            if (item.own) {
              const gone = el("button", "quiet", "✕");
              gone.type = "button";
              gone.title = "Remove this line";
              gone.setAttribute("aria-label", `Remove ${item.label}`);
              gone.addEventListener("click", () => tools.remove(id, item.key));
              row.append(gone);
            }
            rows.set(item.key, row);
          }
          if (list.children[n] !== row) list.insertBefore(row, list.children[n] ?? null);
          const on = ticks[item.key] ?? item.done;
          if (on) done += 1;
          row.querySelector("input").checked = on;
          row.classList.toggle("done", on);
          set(row.querySelector("span"), item.label);
        });
        count.hidden = items.length === 0;
        set(count, done === items.length ? "All done" : `${done} of ${items.length} done`);
        form.hidden = own.length >= 40 || sheet.busy;
        // The new line pushed the box down: it is wanted for the next one.
        // The sheet has grown as far as it can by the next frame.
        if (adding && own.length > had) {
          adding = false;
          requestAnimationFrame(() => (form.hidden ? list : form).scrollIntoView({ block: "nearest" }));
        }
        had = own.length;
      },
    };
  }

  // ───────────── the sheet's tree ─────────────

  // ───────────── weather ─────────────

  const CLOUD = "M9.5 24a5.5 5.5 0 0 1-.6-10.97A7.5 7.5 0 0 1 23.4 14.6 4.8 4.8 0 0 1 23 24Z";
  const HIGH_CLOUD = "M9.5 20a5.5 5.5 0 0 1-.6-10.97A7.5 7.5 0 0 1 23.4 10.6 4.8 4.8 0 0 1 23 20Z";

  // A picture for a kind of weather, drawn here so nothing is fetched.
  function sky(look, night) {
    const picture = svg("svg", { viewBox: "0 0 32 32", class: "sky", "aria-hidden": "true" });
    const add = (tag, kind, attributes) => picture.append(svg(tag, { class: kind, ...attributes }));
    const lines = (kind, d) => add("path", kind, { d });
    const light = (x, y, r) => {
      if (night) {
        const s = r / 6;
        add("path", "moon", {
          transform: `translate(${x} ${y}) scale(${s})`,
          d: "M2.2-6.6A7 7 0 1 0 6.8 2.6 5.6 5.6 0 0 1 2.2-6.6Z",
        });
        return;
      }
      add("circle", "sun", { cx: x, cy: y, r });
      let rays = "";
      for (let n = 0; n < 8; n += 1) {
        const [c, s] = [Math.cos((n * Math.PI) / 4), Math.sin((n * Math.PI) / 4)];
        const at = (far) => `${(x + c * far).toFixed(1)} ${(y + s * far).toFixed(1)}`;
        rays += `M${at(r + 2.2)}L${at(r + 4.6)}`;
      }
      lines("rays", rays);
    };
    if (look === "clear") light(16, 16, 6.5);
    if (look === "partly") {
      light(21, 11, 4.6);
      add("path", "cloud", { d: CLOUD, transform: "translate(-2 3)" });
    }
    if (look === "cloudy") {
      add("path", "cloud back", { d: CLOUD, transform: "translate(8 -1.5) scale(.8)" });
      add("path", "cloud", { d: CLOUD, transform: "translate(-2 2)" });
    }
    if (look === "fog") {
      add("path", "cloud", { d: HIGH_CLOUD, transform: "translate(0 -2)" });
      lines("mist", "M6 22.5h20M9 27h14");
    }
    if (["drizzle", "rain", "sleet", "snow", "storm"].includes(look)) {
      add("path", "cloud", { d: HIGH_CLOUD });
    }
    if (look === "drizzle") lines("drops", "M12 23.5l-.7 2M20 23.5l-.7 2");
    if (look === "rain") lines("drops", "M10.5 23l-1.8 5M16.5 23l-1.8 5M22.5 23l-1.8 5");
    if (look === "sleet") lines("drops", "M11 23l-1.8 5M21.5 23l-1.8 5");
    if (look === "sleet") add("circle", "flake", { cx: 16, cy: 25.5, r: 1.6 });
    if (look === "snow") {
      for (const [cx, cy] of [[10, 24], [16, 27.5], [22, 24]]) add("circle", "flake", { cx, cy, r: 1.6 });
    }
    if (look === "storm") lines("bolt", "M17.5 19l-4 5.5h4l-2.5 5 6-7h-4l2.5-3.5Z");
    return picture;
  }

  // ───────────── music ─────────────

  const clock = (seconds) =>
    `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

  const SIGNS = {
    play: "M8 5v14l11-7z",
    pause: "M7 5h4v14H7zM13 5h4v14h-4z",
    previous: "M6 5h2.4v14H6zM19 5v14L9 12z",
    next: "M15.6 5H18v14h-2.4zM5 5v14l10-7z",
  };

  // The song that plays, with the player's own buttons.
  function music(id, tools) {
    const node = el("div", "music");
    const cover = el("div", "cover");
    const about = el("div", "about");
    const title = el("p", "song");
    const artist = el("p", "artist");
    const album = el("p", "album");
    about.append(title, artist, album);
    const along = el("div", "along");
    const passed = el("span");
    const bar = el("div", "bar");
    bar.append(el("i"));
    const whole = el("span");
    along.append(passed, bar, whole);
    const press = (sign, name, button) => {
      const made = el("button", button);
      const drawn = svg("svg", { viewBox: "0 0 24 24", "aria-hidden": "true" });
      drawn.append(svg("path", { d: SIGNS[sign] }));
      made.append(drawn);
      made.type = "button";
      made.title = name;
      made.setAttribute("aria-label", name);
      made.addEventListener("click", () => tools.music(button));
      return made;
    };
    const play = press("play", "Play", "play_pause");
    const buttons = el("div", "buttons");
    const back = press("previous", "Previous song", "previous");
    const on = press("next", "Next song", "next");
    buttons.append(back, play, on);
    const keeps = el("div", "keeps");
    keeps.append(el("span", "", "Save to notes"));
    const parts = {};
    for (const [part, name] of [["song", "Song"], ["album", "Album"], ["artist", "Artist"]]) {
      const button = el("button", "", name);
      button.type = "button";
      button.title = `Save the ${part} to your notes`;
      button.addEventListener("click", () => tools.keepSong(part, button));
      parts[part] = button;
      keeps.append(button);
    }
    // Which player, when more than one has music.
    const players = el("div", "players");
    players.setAttribute("role", "group");
    players.setAttribute("aria-label", "Player");
    node.append(players, cover, about, along, buttons, keeps);

    let card = {};
    let shown = "";
    let pictured = null;
    let shownOnce = false;

    function picture(source) {
      if (pictured === source) return;
      pictured = source;
      const none = () => cover.replaceChildren(el("span", "none", "♫"));
      const draw = (agreed) =>
        window.AlwaysBotPicture.load(source, agreed).then((result) => {
          // Another song came meanwhile.
          if (pictured !== source) return;
          if (result.kind === "ask") {
            const ask = el("button", "", "Show the cover");
            ask.type = "button";
            ask.title = `Loads it from ${result.site}`;
            ask.addEventListener("click", () => draw(true));
            cover.replaceChildren(ask);
            return;
          }
          const img = el("img");
          img.alt = "";
          img.addEventListener("error", none);
          img.src = result.data;
          cover.replaceChildren(img);
        }, () => pictured === source && none());
      none();
      if (source) draw(false);
    }

    // The player is asked every two seconds; between, the clock goes on.
    function tick() {
      const since = card.playing ? Math.max(Date.now() / 1000 - card.at, 0) : 0;
      const at = Math.min(card.position + since, card.length);
      set(passed, clock(at));
      bar.firstChild.style.width = `${(100 * at) / card.length}%`;
    }
    const timer = setInterval(() => {
      if (node.isConnected) shownOnce = true;
      else if (shownOnce) clearInterval(timer);
      if (card.playing && card.length) tick();
    }, 500);

    return {
      node,
      update(slot) {
        const next = JSON.stringify(slot.card);
        if (next === shown) return;
        shown = next;
        card = slot.card;
        const plays = Boolean(card.title);
        node.classList.toggle("idle", !plays);
        set(title, plays ? card.title : "Nothing is playing");
        set(artist, plays ? card.artist : `Start a song in ${card.player || "your music player"} and it shows up here.`);
        set(album, card.album);
        title.title = card.title;
        play.querySelector("path").setAttribute("d", SIGNS[card.playing ? "pause" : "play"]);
        play.title = card.playing ? "Pause" : "Play";
        play.setAttribute("aria-label", play.title);
        along.hidden = !plays || !card.length;
        buttons.hidden = keeps.hidden = !plays;
        parts.album.hidden = !card.album;
        parts.artist.hidden = !card.artist;
        back.disabled = !card.previous;
        on.disabled = !card.next;
        players.hidden = !card.players.length;
        players.replaceChildren(
          ...card.players.map((player) => {
            const button = el("button", "", player.name);
            button.type = "button";
            button.setAttribute("aria-pressed", player.shown);
            button.addEventListener("click", () => tools.player(player.program));
            return button;
          }),
        );
        picture(card.cover);
        if (card.length) {
          set(whole, clock(card.length));
          tick();
        }
      },
    };
  }

  // ───────────── cards with something to press ─────────────

  const ago = (at) => {
    const gone = Math.max(Math.floor(Date.now() / 1000) - at, 0);
    if (gone < 60) return "just now";
    if (gone < 3600) return `${Math.floor(gone / 60)} min ago`;
    if (gone < 86400) return `${Math.floor(gone / 3600)} h ago`;
    const days = Math.floor(gone / 86400);
    return days === 1 ? "yesterday" : `${days} days ago`;
  };
  const left = (seconds) => {
    const s = Math.max(Math.round(seconds), 0);
    const hours = Math.floor(s / 3600);
    const two = (n) => String(n).padStart(2, "0");
    return hours ? `${hours}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
  };

  function pressButton(button, tools) {
    const made = el("button", button.main ? "main" : "", button.label);
    made.type = "button";
    made.addEventListener("click", () => tools.press(button.key, null, made));
    return made;
  }

  const BLOCKS = {
    heading: () => {
      const node = el("h3");
      return { node, update: (b) => set(node, b.text) };
    },
    note: () => {
      const node = el("p", "note");
      return { node, update: (b) => set(node, b.text) };
    },
    buttons: (tools) => {
      const node = el("div", "presses");
      return { node, update: (b) => node.replaceChildren(...b.buttons.map((one) => pressButton(one, tools))) };
    },
    dial: (tools) => {
      const node = el("div", "dial");
      const ring = svg("svg", { viewBox: "0 0 100 100", "aria-hidden": "true" });
      const round = { cx: 50, cy: 50, r: 45, fill: "none", "stroke-width": 7 };
      const done = svg("circle", { ...round, class: "done", pathLength: 100 });
      ring.append(svg("circle", { ...round, class: "whole" }), done);
      const face = el("div", "face");
      const time = el("strong");
      face.append(ring, time);
      const about = el("div", "about");
      const name = el("p", "name");
      const presses = el("div", "presses");
      about.append(name, presses);
      node.append(face, about);
      let b = null;
      const tick = () => {
        if (!b) return;
        const rest = b.over ? 0 : b.until ? b.until - Date.now() / 1000 : b.left;
        set(time, b.over ? "Time!" : left(rest));
        done.setAttribute("stroke-dasharray", `${Math.min(Math.max((100 * rest) / b.total, 0), 100)} 100`);
      };
      return {
        node,
        tick,
        update(block) {
          b = block;
          node.classList.toggle("over", b.over);
          node.classList.toggle("held", !b.over && !b.until && b.key !== "ready");
          set(name, b.over ? `${b.name}: time is up` : b.until || b.key === "ready" ? b.name : `${b.name}, paused`);
          presses.replaceChildren(...b.buttons.map((one) => pressButton(one, tools)));
          tick();
        },
      };
    },
    switch: (tools) => {
      const node = el("label", "switch");
      const words = el("span", "words");
      const label = el("span");
      const detail = el("small");
      words.append(label, detail);
      const box = el("input");
      box.type = "checkbox";
      box.setAttribute("role", "switch");
      let b = null;
      let turned = 0;
      box.addEventListener("change", () => {
        turned = Date.now();
        tools.press(b.key, box.checked, null, () => {
          box.checked = b.on;
          turned = 0;
        });
      });
      node.append(words, box);
      return {
        node,
        update(block) {
          b = block;
          set(label, b.label);
          set(detail, b.detail);
          // What was read before the turn took hold does not turn it back.
          if (Date.now() - turned > 1500) box.checked = b.on;
        },
      };
    },
    slider: (tools) => {
      const node = el("div", "slider");
      const label = el("span");
      const range = el("input");
      range.type = "range";
      const value = el("output");
      node.append(label, range, value);
      let b = null;
      let touched = 0;
      let waiting = null;
      const send = () => {
        waiting = null;
        tools.press(b.key, Number(range.value));
      };
      const fill = () => {
        const at = (100 * (range.value - range.min)) / (range.max - range.min);
        range.style.setProperty("--at", `${at}%`);
        set(value, `${range.value}${b.unit}`);
      };
      range.addEventListener("input", () => {
        touched = Date.now();
        fill();
        waiting ??= setTimeout(send, 150);
      });
      return {
        node,
        update(block) {
          b = block;
          set(label, b.label);
          label.hidden = !b.label;
          range.setAttribute("aria-label", b.detail || b.label);
          if (Date.now() - touched < 1500) return;
          Object.assign(range, { min: b.min, max: b.max, step: b.step });
          range.value = b.value;
          fill();
        },
      };
    },
    stepper: (tools) => {
      const node = el("div", "stepper");
      const words = el("span", "words");
      const label = el("span");
      const detail = el("small");
      words.append(label, detail);
      const value = el("output");
      let b = null;
      let now = 0;
      let touched = 0;
      let waiting = null;
      const step = (sign, name, by) => {
        const made = el("button", "", sign);
        made.type = "button";
        made.addEventListener("click", () => {
          touched = Date.now();
          now = Math.min(Math.max(now + by * b.step, b.min), b.max);
          set(value, `${now}${b.unit}`);
          clearTimeout(waiting);
          waiting = setTimeout(() => tools.press(b.key, now), 600);
        });
        return { made, name };
      };
      const less = step("−", "less", -1);
      const more = step("+", "more", 1);
      node.append(words, less.made, value, more.made);
      return {
        node,
        update(block) {
          b = block;
          set(label, b.label);
          set(detail, b.detail);
          for (const { made, name } of [less, more]) made.setAttribute("aria-label", `${b.label}: ${name}`);
          if (Date.now() - touched < 2500) return;
          now = b.value;
          set(value, `${now}${b.unit}`);
        },
      };
    },
    line: (tools) => {
      const node = el("div", "line");
      const words = el("div", "words");
      const title = el("p", "title");
      const small = el("p", "small");
      words.append(title, small);
      const state = el("strong", "state");
      const presses = el("span", "presses");
      node.append(words, state, presses);
      let b = null;
      const tick = () => {
        if (b) set(small, [b.at ? ago(b.at) : "", b.detail].filter(Boolean).join(" · "));
      };
      node.addEventListener("dragstart", (event) => {
        if (!b.carry) return;
        event.dataTransfer.effectAllowed = "copy";
        if (b.carry.file) event.dataTransfer.setData("text/uri-list", `${b.carry.file}\r\n`);
        event.dataTransfer.setData("text/plain", b.carry.file ?? b.carry.text);
      });
      return {
        node,
        tick,
        update(block) {
          b = block;
          node.dataset.tone = b.tone;
          node.classList.toggle("carried", Boolean(b.carry));
          node.draggable = Boolean(b.carry);
          node.title = b.carry ? "Drag it into another program" : "";
          if (b.page) {
            const link = el("button", "page", b.title);
            link.type = "button";
            link.title = b.page;
            link.addEventListener("click", () => tools.press(`page:${b.key}`));
            title.replaceChildren(link);
          } else {
            set(title, b.title);
          }
          set(state, b.state);
          state.hidden = !b.state;
          presses.replaceChildren(...b.buttons.map((one) => pressButton(one, tools)));
          presses.hidden = !b.buttons.length;
          tick();
          small.hidden = !small.textContent;
        },
      };
    },
    zone: (tools, card) => {
      const node = el("div", "zone");
      const name = el("p", "name");
      const time = el("strong");
      const detail = el("p", "small");
      const day = el("div", "day");
      day.title = "Point at an hour to see it everywhere";
      const gone = el("button", "gone", "✕");
      gone.type = "button";
      node.append(name, time, gone, detail, day);
      let b = null;
      const WORK = [9, 17];
      const at = (event) => {
        const box = day.getBoundingClientRect();
        card.pointed((24 * (event.clientX - box.left)) / box.width);
      };
      day.addEventListener("pointermove", at);
      day.addEventListener("pointerdown", at);
      day.addEventListener("pointerleave", () => card.pointed(null));
      gone.addEventListener("click", () => tools.press(`drop:${b.key}`));
      // The hour of the user's own day it is there, from 0 to 24.
      const there = (hour) => (((hour + b.ahead / 60) % 24) + 24) % 24;
      return {
        node,
        // `hour` of the user's day, when the pointer is on one.
        point(hour) {
          const now = new Date();
          const shown = hour ?? now.getHours() + now.getMinutes() / 60;
          node.style.setProperty("--now", `${(100 * shown) / 24}%`);
          if (hour === null) return set(time, b.time);
          const minutes = Math.round((there(hour) * 60) / 15) * 15 % 1440;
          const twelve = /[ap]m/i.test(b.time);
          const h = Math.floor(minutes / 60);
          const mm = String(minutes % 60).padStart(2, "0");
          set(time, twelve ? `${h % 12 || 12}:${mm} ${h < 12 ? "AM" : "PM"}` : `${String(h).padStart(2, "0")}:${mm}`);
        },
        update(block) {
          b = block;
          set(name, b.name);
          set(detail, b.detail);
          node.classList.toggle("working", b.working);
          gone.hidden = b.here;
          gone.setAttribute("aria-label", `Take ${b.name} off`);
          gone.title = gone.getAttribute("aria-label");
          // One field for each hour of the user's day.
          day.replaceChildren(
            ...Array.from({ length: 24 }, (_, hour) => {
              const h = there(hour + 0.5);
              return el("i", h >= WORK[0] && h < WORK[1] ? "work" : h >= 7 && h < 22 ? "awake" : "");
            }),
          );
        },
      };
    },
    entry: (tools) => {
      const node = el("form", "entry");
      const box = el("input");
      box.type = "text";
      box.maxLength = 300;
      box.spellcheck = false;
      const send = el("button");
      node.append(box, send);
      let key = "";
      node.addEventListener("submit", (event) => {
        event.preventDefault();
        const text = box.value.trim();
        if (!text) return;
        box.value = "";
        tools.press(key, text, null, () => (box.value = text));
      });
      return {
        node,
        update(b) {
          key = b.key;
          box.placeholder = b.hint;
          box.setAttribute("aria-label", b.hint);
          set(send, b.button);
        },
      };
    },
  };

  // A card made of a few kinds of blocks. A block keeps its place on the
  // page while its values change, so nothing jumps under the pointer.
  function panel(id, tools) {
    const node = el("div", "panel");
    let made = [];
    const card = {
      pointed: (hour) => made.forEach((one) => one.does.point?.(hour)),
    };
    const name = (block) => `${block.is}\n${block.key ?? ""}`;
    let once = false;
    const timer = setInterval(() => {
      if (node.isConnected) once = true;
      else if (once) clearInterval(timer);
      for (const one of made) one.does.tick?.();
    }, 1000);
    return {
      node,
      update(slot) {
        const before = new Map();
        for (const one of made) {
          before.set(one.name, [...(before.get(one.name) ?? []), one]);
        }
        made = slot.card.blocks.map((block) => {
          const one = before.get(name(block))?.shift() ?? { name: name(block), does: BLOCKS[block.is](tools, card), said: "" };
          const said = JSON.stringify(block);
          if (said !== one.said) one.does.update(block);
          one.said = said;
          return one;
        });
        const nodes = made.map((one) => one.does.node);
        const same = nodes.length === node.children.length && nodes.every((one, at) => one === node.children[at]);
        if (!same) node.replaceChildren(...nodes);
        if (!node.querySelector(".zone .day:hover")) card.pointed(null);
      },
    };
  }

  const degrees = (value) => `${value}°`;
  // Cold to warm, by degrees Celsius.
  const WARMTH = [
    [-15, [116, 92, 214]],
    [0, [58, 134, 224]],
    [10, [32, 168, 178]],
    [18, [96, 178, 84]],
    [25, [240, 170, 32]],
    [35, [226, 76, 48]],
  ];
  function warmth(value, scale) {
    const c = scale === "F" ? ((value - 32) * 5) / 9 : value;
    const above = WARMTH.findIndex(([at]) => at >= c);
    if (above === 0) return `rgb(${WARMTH[0][1].join(" ")})`;
    if (above < 0) return `rgb(${WARMTH.at(-1)[1].join(" ")})`;
    const [[a, from], [b, to]] = [WARMTH[above - 1], WARMTH[above]];
    const share = (c - a) / (b - a);
    return `rgb(${from.map((n, i) => Math.round(n + (to[i] - n) * share)).join(" ")})`;
  }

  // Each kind of alert has its own shape, so that it is told without color.
  const ALERTS = {
    warning: ["M16 3.5L30 28H2Z", "M16 12v8M16 24v.1"],
    watch: ["M16 5L28 26.5H4Z", "M16 13v6.5M16 23v.1"],
    advisory: ["M16 2.5L29.5 16 16 29.5 2.5 16Z", "M16 9.5v8M16 22v.1"],
    statement: ["M16 3a13 13 0 1 0 .01 0Z", "M16 15v8M16 9.5v.1"],
  };
  function sign(kind) {
    const picture = svg("svg", { viewBox: "0 0 32 32", class: "sign", "aria-hidden": "true" });
    const [shape, mark] = ALERTS[kind];
    picture.append(svg("path", { class: "shape", d: shape }), svg("path", { class: "mark", d: mark }));
    return picture;
  }

  // The mark of a button that opens the browser.
  function outward() {
    const picture = svg("svg", { viewBox: "0 0 16 16", class: "out", "aria-hidden": "true" });
    picture.append(svg("path", { d: "M6 3.5H3.5v9h9V10M9 3h4v4M13 3L7.5 8.5" }));
    return picture;
  }

  function weather(id, tools) {
    const node = el("div", "weather");
    // Which hour is looked at outlives fresh numbers.
    let at = null;
    let shown = "";
    let ending = null;

    function alerts(list) {
      const box = el("ul", "alerts");
      box.setAttribute("aria-label", "Official weather alerts");
      for (const alert of list) {
        const row = el("li");
        const open = el("button", alert.kind);
        open.type = "button";
        open.title = `Read the alert at ${new URL(alert.link).host}`;
        const words = el("span", "words");
        words.append(el("strong", "", alert.name));
        const more = [alert.when, alert.from].filter(Boolean).join(" · ");
        words.append(el("span", "faint", more));
        open.append(sign(alert.kind), words, outward());
        open.addEventListener("click", () => tools.link(alert.link));
        row.append(open);
        box.append(row);
      }
      return box;
    }

    function top(card) {
      const box = el("div", `now ${card.look}${card.night ? " night" : ""}`);
      const words = el("div");
      const big = el("p", "big", degrees(card.temperature));
      big.append(el("small", "", card.scale));
      const more = [];
      if (card.feels !== null) more.push(`Feels like ${degrees(card.feels)}`);
      if (card.high !== null) more.push(`High ${degrees(card.high)}`);
      if (card.low !== null) more.push(`Low ${degrees(card.low)}`);
      words.append(big, el("p", "say", card.sky), el("p", "more", more.join(" · ")));
      if (card.radar) {
        const radar = el("button", "radar", "Radar");
        radar.type = "button";
        radar.title = "Open the National Weather Service's radar map";
        radar.append(outward());
        radar.addEventListener("click", () => tools.link(card.radar));
        words.append(radar);
      }
      box.append(words, sky(card.look, card.night));
      if (card.note) box.append(el("p", "note", card.note));
      return box;
    }

    function hours({ hours: list }) {
      const box = el("section", "hours");
      const read = el("p", "read");
      const plot = el("div", "plot");
      plot.tabIndex = 0;
      plot.setAttribute("role", "img");
      const values = list.map((hour) => hour.temperature);
      const [least, most] = [Math.min(...values), Math.max(...values)];
      // A few degrees over a day look like a few degrees.
      const span = Math.max(most - least, 6);
      const base = (least + most - span) / 2;
      const x = (n) => ((n + 0.5) / list.length) * 100;
      const y = (n) => 94 - ((values[n] - base) / span) * 84;
      const picture = svg("svg", { preserveAspectRatio: "none", viewBox: "0 0 100 100" });
      const path = values.map((_, n) => `${x(n).toFixed(2)} ${y(n).toFixed(2)}`).join(" L ");
      picture.append(
        svg("path", { class: "area", d: `M ${x(0)} 100 L ${path} L ${x(list.length - 1)} 100 Z` }),
        svg("path", { class: "line", d: `M ${path}`, "vector-effect": "non-scaling-stroke" }),
      );
      const curve = el("div", "curve");
      const [rule, dot] = [el("span", "rule"), el("span", "dot")];
      curve.append(picture, rule, dot);
      const marks = el("div", "marks");
      const rain = el("div", "rain");
      const times = el("div", "times");
      list.forEach((hour, n) => {
        const bar = el("span");
        bar.style.height = `${hour.chance ?? 0}%`;
        rain.append(bar);
        if (n % 4 !== 0) return;
        const mark = el("span");
        mark.append(sky(hour.look, hour.night), el("b", "", degrees(hour.temperature)));
        const label = el("span", "", hour.label);
        for (const part of [mark, label]) part.style.left = `${x(n)}%`;
        marks.append(mark);
        times.append(label);
      });
      plot.append(marks, curve);
      const wettest = Math.max(...list.map((hour) => hour.chance ?? 0));
      if (wettest > 0) plot.append(rain);
      plot.append(times);

      function show() {
        const n = Math.min(at ?? 0, list.length - 1);
        rule.hidden = at === null;
        for (const mark of [rule, dot]) mark.style.left = `${x(n)}%`;
        dot.style.top = `${y(n)}%`;
        [...rain.children].forEach((bar, i) => bar.classList.toggle("on", at !== null && i === n));
        if (at === null) {
          const drops = wettest > 0 ? el("span", "key", "Chance of rain or snow") : "";
          read.replaceChildren(el("span", "title", `Next ${list.length} hours`), drops);
          return;
        }
        const hour = list[n];
        const wet = [hour.chance === null ? "" : `${hour.chance}%`, hour.amount].filter(Boolean).join(", ");
        read.replaceChildren(
          el("strong", "", `${hour.label} ${degrees(hour.temperature)}`),
          el("span", "faint", [hour.sky, wet && `${hour.look === "snow" ? "snow" : "rain"} ${wet}`].filter(Boolean).join(" · ")),
        );
      }
      plot.addEventListener("pointermove", (event) => {
        const place = plot.getBoundingClientRect();
        const share = Math.min(Math.max((event.clientX - place.left) / place.width, 0), 0.9999);
        at = Math.floor(share * list.length);
        show();
      });
      for (const gone of ["pointerleave", "blur"]) {
        plot.addEventListener(gone, () => {
          at = null;
          show();
        });
      }
      plot.addEventListener("keydown", (event) => {
        const by = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
        if (!by) return;
        event.preventDefault();
        at = Math.min(Math.max((at ?? -1) + by, 0), list.length - 1);
        show();
        plot.setAttribute("aria-label", read.textContent);
      });
      plot.setAttribute(
        "aria-label",
        `Next ${list.length} hours: from ${degrees(least)} to ${degrees(most)}. Arrow keys read each hour.`,
      );
      show();
      box.append(read, plot);
      return box;
    }

    function days({ days: list, scale }) {
      const box = el("section", "days");
      const rows = el("ul");
      const least = Math.min(...list.map((day) => day.low));
      const span = Math.max(Math.max(...list.map((day) => day.high)) - least, 1);
      for (const day of list) {
        const row = el("li");
        const wet = [day.chance === null ? "" : `${day.chance}%`, day.amount].filter(Boolean).join(", ");
        row.title = [day.sky, wet].filter(Boolean).join(" · ");
        const picture = el("span", "look");
        picture.setAttribute("role", "img");
        picture.setAttribute("aria-label", day.sky);
        picture.append(sky(day.look, false));
        const track = el("span", "range");
        const fill = el("span");
        fill.style.left = `${((day.low - least) / span) * 100}%`;
        fill.style.right = `${100 - ((day.high - least) / span) * 100}%`;
        fill.style.setProperty("--cool", warmth(day.low, scale));
        fill.style.setProperty("--warm", warmth(day.high, scale));
        track.append(fill);
        row.append(
          el("span", "day", day.label),
          picture,
          el("span", "chance", day.chance >= 10 ? `${day.chance}%` : ""),
          el("span", "low", degrees(day.low)),
          track,
          el("span", "high", degrees(day.high)),
        );
        rows.append(row);
      }
      box.append(el("p", "title", `Next ${list.length} days`), rows);
      return box;
    }

    function daylight({ rise, set: down, passed }) {
      const box = el("section", "daylight");
      const arc = svg("svg", { viewBox: "0 0 120 34", "aria-hidden": "true" });
      arc.append(svg("path", { class: "way", d: "M8 30A54 40 0 0 1 112 30" }));
      if (passed !== null) {
        // Along the same ellipse, from its left end to its right one.
        const wide = Math.acos(52 / 54);
        const turn = Math.PI - wide - passed * (Math.PI - 2 * wide);
        const [cx, cy] = [60 + 54 * Math.cos(turn), 30 + 40 * Math.sin(wide) - 40 * Math.sin(turn)];
        arc.append(svg("circle", { class: "sun", cx: cx.toFixed(1), cy: cy.toFixed(1), r: 4.5 }));
      }
      const end = (name, time) => {
        const side = el("p");
        side.append(el("span", "faint", name), el("strong", "", time));
        return side;
      };
      box.append(end("Sunrise", rise), arc, end("Sunset", down));
      return box;
    }

    function facts(list) {
      const box = el("dl", "facts");
      for (const fact of list) {
        const tile = el("div");
        const value = el("dd", "", fact.value);
        if (fact.turn !== null) {
          const arrow = svg("svg", { viewBox: "-8 -8 16 16", class: "arrow", "aria-hidden": "true" });
          arrow.append(svg("path", { d: "M0-6.5L4.5 5.5 0 3-4.5 5.5Z", transform: `rotate(${fact.turn})` }));
          value.append(arrow);
        }
        tile.append(el("dt", "", fact.label), value);
        if (fact.detail) tile.append(el("dd", "detail", fact.detail));
        box.append(tile);
      }
      return box;
    }

    function update({ card }) {
      // An alert leaves when it is over, also when the weather could not be
      // fetched again since.
      const now = Date.now() / 1000;
      const active = card.alerts.filter((alert) => alert.over === null || alert.over > now);
      clearTimeout(ending);
      const next = Math.min(...active.map((alert) => alert.over ?? Infinity)) - now;
      if (next < Infinity) {
        ending = setTimeout(() => node.isConnected && update({ card }), Math.min(next + 1, 3600) * 1000);
      }
      const key = JSON.stringify([card, active.length]);
      if (key === shown) return;
      shown = key;
      const held = node.contains(document.activeElement);
      const button = document.activeElement?.closest?.("button")?.textContent;
      const left = el("div", "ahead");
      if (card.hours.length > 1) left.append(hours(card));
      if (card.sun) left.append(daylight(card.sun));
      node.replaceChildren(...(active.length ? [alerts(active)] : []), top(card));
      if (card.alerts_note) node.append(el("p", "unsure", card.alerts_note));
      if (left.children.length) node.append(left);
      if (card.days.length) node.append(days(card));
      if (card.facts.length) node.append(facts(card.facts));
      if (!held) return;
      const same = button && [...node.querySelectorAll("button")].find((b) => b.textContent === button);
      (same || node.querySelector(".plot"))?.focus();
    }

    return { node, update };
  }

  function body(root, tools) {
    let shape = "";
    let parts = new Map();

    // Builds the tree, keeping every part that is still there.
    function build(sheet) {
      const before = parts;
      parts = new Map();
      const components = new Map(sheet.surface.components.map((part) => [part.id, part]));
      const only = sheet.surface.components.filter((part) => part.data).length === 1;
      const make = (id) => {
        const part = components.get(id);
        if (!part) return null;
        if (part.component === "Stack" || part.component === "Columns") {
          const node = el("div", part.component.toLowerCase());
          if (part.columns) node.dataset.columns = part.columns;
          node.append(...part.children.map(make).filter(Boolean));
          return node;
        }
        if (part.component === "Request") {
          // The words are ours, whatever the program calls it.
          const name = part.action.event.name;
          if (name === "refresh" || !sheet.can_ask) return null;
          const button = el("button", "request", name === "explain" ? "Explain this" : "Compare these");
          button.type = "button";
          button.addEventListener("click", () => tools.ask(button.textContent));
          return button;
        }
        const old = before.get(id);
        let entry = old?.kind === part.component ? old : null;
        if (!entry) {
          const made = builders[part.component]?.(id, tools);
          if (!made) return null;
          const box = el("section", `part ${part.component.toLowerCase()}-part`);
          const label = el("h3");
          box.append(label, made.node);
          entry = { ...made, kind: part.component, box, heading: label };
        }
        entry.label = part.label;
        set(entry.heading, part.label);
        // The one part of a sheet is what its title says, but an item's label
        // was chosen.
        const plain = only && sheet.origin.from !== "item";
        entry.heading.hidden = plain || part.label === sheet.title;
        parts.set(id, entry);
        return entry.box;
      };
      const top = components.get("root");
      const nodes = (top?.children ?? []).map(make).filter(Boolean);
      // Moving a node that has the cursor would lose it, so only what
      // changed place is touched.
      nodes.forEach((node, n) => {
        if (root.children[n] !== node) root.insertBefore(node, root.children[n] ?? null);
      });
      while (root.children.length > nodes.length) root.lastChild.remove();
    }

    return {
      update(sheet) {
        if (!sheet.surface) return;
        const next = JSON.stringify([sheet.surface.components, sheet.title, sheet.can_ask]);
        if (next !== shape) {
          shape = next;
          build(sheet);
        }
        for (const [id, part] of parts) {
          const slot = sheet.surface.dataModel.slots[id];
          if (slot) part.update(slot, sheet, part.label);
        }
      },
    };
  }

  window.AlwaysBotParts = { body, el, svg, sky };
})();
