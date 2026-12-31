// The ready-made pieces of items the user designs: a wall of pictures,
// lines with a value and a small chart, a price over time, a budget, a
// currency converter and so on. Rust works out what is in them
// (`canvas::item::draw`); here they are drawn. Everything is set as text.
//
// window.AlwaysBotPieces.build(id, tools) returns { node, update(slot, sheet, label) }.

(() => {
  "use strict";

  const { el, svg } = window.AlwaysBotParts;
  const invoke = (...given) => window.__TAURI__.core.invoke(...given);

  // ───────────── numbers ─────────────

  // The same writing as `canvas::item::draw::said` in Rust.
  function said(n, money = "") {
    const size = Math.abs(n);
    const most = Number.isInteger(n) ? 0 : size >= 1 ? 2 : size >= 0.01 ? 4 : 6;
    const least = money && most ? 2 : 0;
    const digits = { minimumFractionDigits: least, maximumFractionDigits: most };
    if (/^[A-Z]{3}$/.test(money)) {
      return n.toLocaleString("en-US", { style: "currency", currency: money, ...digits });
    }
    return `${n.toLocaleString("en-US", digits)}${money ? ` ${money}` : ""}`;
  }

  // Up or down shows as an arrow, not by color alone.
  function change(percent, after = "") {
    const flat = Math.abs(percent) < 0.005;
    const way = flat ? "flat" : percent > 0 ? "up" : "down";
    const arrow = { flat: "", up: "▲ ", down: "▼ " }[way];
    const text = Math.abs(percent).toLocaleString("en-US", {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    });
    const node = el("span", `change ${way}`, `${arrow}${text}%${after}`);
    if (!flat) node.setAttribute("aria-label", `${way} ${text}%${after}`);
    return node;
  }

  // Beside a value past a limit the user set.
  const past = () => el("span", "limit", "past your limit");

  // ───────────── small lines ─────────────

  function spark(values) {
    const picture = svg("svg", {
      class: "spark", viewBox: "0 0 100 30", preserveAspectRatio: "none", "aria-hidden": "true",
    });
    if (values.length < 2) return picture;
    const [low, high] = [Math.min(...values), Math.max(...values)];
    const d = values
      .map((value, n) => {
        const y = high === low ? 15 : 28 - ((value - low) / (high - low)) * 26;
        return `${n ? "L" : "M"}${((n / (values.length - 1)) * 100).toFixed(2)} ${y.toFixed(2)}`;
      })
      .join("");
    picture.append(svg("path", { d, "vector-effect": "non-scaling-stroke" }));
    return picture;
  }

  // ───────────── pictures ─────────────

  // A few at a time, so that a wall of them does not hold up the rest.
  const waiting = [];
  let loading = 0;
  function next() {
    if (loading >= 4 || !waiting.length) return;
    const { source, agreed, done, failed } = waiting.shift();
    loading += 1;
    window.AlwaysBotPicture.load(source, agreed)
      .then(done, failed)
      .finally(() => {
        loading -= 1;
        next();
      });
    next();
  }
  const load = (source, agreed) =>
    new Promise((done, failed) => {
      waiting.push({ source, agreed, done, failed });
      next();
    });

  // The pictures of a piece. They stay when the rest is drawn again. A site
  // the user has not allowed is asked about once for all its pictures.
  function album() {
    const frames = new Map(); // address -> its frame
    const asks = new Map(); // site -> frames that wait for a yes
    const question = el("div", "sites");
    function ask() {
      question.replaceChildren(
        ...[...asks].map(([site, frames]) => {
          const button = el("button", "", `Show the pictures from ${site}`);
          button.type = "button";
          button.addEventListener("click", () => {
            asks.delete(site);
            ask();
            for (const fill of frames) fill(true);
          });
          return button;
        }),
      );
      question.hidden = !asks.size;
    }
    ask();
    function frame(source, title) {
      let node = frames.get(source);
      if (!node) {
        node = el("button", "frame");
        node.type = "button";
        const fill = (agreed) =>
          load(source, agreed).then(
            (result) => {
              if (result.kind === "ask") {
                asks.set(result.site, [...(asks.get(result.site) ?? []), fill]);
                ask();
                return;
              }
              const img = el("img");
              img.alt = "";
              img.addEventListener("error", () => node.classList.add("none"));
              img.src = result.data;
              node.replaceChildren(img);
              node.classList.remove("none");
              node.disabled = false;
            },
            (why) => {
              node.classList.add("none");
              node.title = String(why);
            },
          );
        node.disabled = true;
        node.addEventListener("click", () => {
          invoke("open_picture", { source }).catch((why) => (node.title = String(why)));
        });
        fill(false);
        frames.set(source, node);
      }
      node.setAttribute("aria-label", `Open the picture of ${title || "this"}`);
      return node;
    }
    return {
      question,
      // One picture can stand in a list twice; a node cannot.
      frame(source, title, used) {
        if (!source || used.has(source)) return el("span", "frame none");
        used.add(source);
        return frame(source, title);
      },
      only(used) {
        for (const source of frames.keys()) if (!used.has(source)) frames.delete(source);
      },
    };
  }

  // ───────────── one for each kind ─────────────
  // Each takes the piece's node and returns what draws it again.

  const kinds = {
    pictures(node) {
      const pictures = album();
      const wall = el("ul", "wall");
      node.append(pictures.question, wall);
      return ({ size, items }) => {
        wall.dataset.size = size;
        const used = new Set();
        wall.replaceChildren(
          ...items.map((item) => {
            const tile = el("li");
            const top = el("div", "top");
            top.append(pictures.frame(item.picture, item.title, used));
            if (item.badge) top.append(el("span", "badge", item.badge));
            tile.append(top);
            if (item.title) tile.append(el("strong", "", item.title));
            if (item.detail) tile.append(el("span", "faint", item.detail));
            tile.title = [item.title, item.detail, item.badge].filter(Boolean).join("\n");
            return tile;
          }),
        );
        pictures.only(used);
      };
    },

    cards(node) {
      const pictures = album();
      const list = el("ul", "lines");
      node.append(pictures.question, list);
      return ({ size, items }) => {
        list.dataset.size = size;
        const used = new Set();
        const [some, trends] = [items.some((i) => i.picture), items.some((i) => i.trend.length > 1)];
        list.replaceChildren(
          ...items.map((item) => {
            const line = el("li");
            if (some) line.append(pictures.frame(item.picture, item.title, used));
            const name = el("div", "name");
            name.append(el("strong", "", item.title));
            if (item.detail) name.append(el("span", "faint", item.detail));
            line.append(name);
            if (trends) line.append(spark(item.trend));
            const value = el("div", "value");
            if (item.value) value.append(el("strong", item.alert ? "past" : "", item.value));
            if (item.alert) value.append(past());
            if (item.change !== null) value.append(change(item.change));
            if (value.children.length) line.append(value);
            return line;
          }),
        );
        pictures.only(used);
      };
    },

    number(node) {
      return ({ value, change: by, detail, trend, alert }) => {
        const big = el("p", "big");
        big.append(el("strong", alert ? "past" : "", value));
        if (alert) big.append(past());
        if (by !== null) big.append(change(by));
        node.replaceChildren(big);
        if (detail) node.append(el("p", "faint", detail));
        if (trend.length > 1) node.append(spark(trend));
      };
    },

    dial(node) {
      return ({ share, value, detail }) => {
        const round = svg("svg", { viewBox: "0 0 120 68", "aria-hidden": "true" });
        const arc = "M10 60A50 50 0 0 1 110 60";
        round.append(svg("path", { d: arc, class: "way" }));
        const part = Math.min(Math.max(share, 0), 1) * Math.PI * 50;
        round.append(
          svg("path", { d: arc, class: share > 1 ? "on over" : "on", "stroke-dasharray": `${part} 400` }),
        );
        const text = el("p");
        text.append(el("strong", "", value), el("span", "faint", detail));
        node.replaceChildren(round, text);
      };
    },

    line: chart,

    timeline(node) {
      return ({ items }) => {
        const list = el("ol", "timeline");
        for (const item of items) {
          const line = el("li", item.ahead ? "ahead" : "");
          line.append(el("span", "when", item.when), el("strong", "", item.title));
          if (item.detail) line.append(el("span", "faint", item.detail));
          list.append(line);
        }
        node.replaceChildren(list);
      };
    },

    budget(node) {
      const row = (entry, className) => {
        const line = el(className ? "div" : "li", `spent ${className} ${entry.share > 1 ? "over" : ""}`);
        const track = el("span", "track");
        const fill = el("span", "fill");
        fill.style.width = `${Math.min(Math.max(entry.share, 0), 1) * 100}%`;
        track.append(fill);
        line.append(
          el("strong", "name", entry.label), el("span", "said", entry.said), track,
          el("span", "left", entry.left),
        );
        return line;
      };
      return ({ items, total }) => {
        const list = el("ul");
        list.append(...items.map((item) => row(item, "")));
        node.replaceChildren(row(total, "total"), list);
      };
    },

    converter,

    calendar(node) {
      return ({ from, days }) => {
        const top = Math.max(...days, 0);
        const first = new Date(`${from}T12:00:00`);
        const grid = el("div", "squares");
        grid.setAttribute("role", "img");
        // The week starts on Monday.
        const skip = (first.getDay() + 6) % 7;
        const day = (n) => new Date(first.getFullYear(), first.getMonth(), first.getDate() + n, 12);
        const written = (date) => date.toLocaleDateString("en-US", { month: "short", day: "numeric" });
        days.forEach((value, n) => {
          const square = el("span");
          square.dataset.much = value > 0 && top > 0 ? Math.ceil((value / top) * 4) : 0;
          square.title = `${written(day(n))}: ${said(value)}`;
          if (!n) square.style.gridRowStart = skip + 1;
          grid.append(square);
        });
        const active = days.filter((value) => value > 0).length;
        grid.setAttribute("aria-label", `${active} of ${days.length} days have something`);
        const ends = el("p", "ends faint");
        ends.append(
          el("span", "", written(first)), el("span", "", `${active} days`),
          el("span", "", written(day(days.length - 1))),
        );
        node.replaceChildren(grid, ends);
      };
    },

    finder,
    log,
    kanban,

    button(node, id, tools) {
      let slot = null;
      const go = push("", (button) => tools.run(slot.at, button));
      const under = el("p", "faint");
      node.append(go, under);
      return (next) => {
        slot = next;
        go.textContent = slot.label;
        under.textContent = `${slot.detail} · I ask in my chat first`;
      };
    },

    // The word says how it is; the mark's shape differs too, not only its
    // color.
    status(node) {
      const list = el("ul");
      node.append(list);
      const marks = { good: "✓", warn: "!", bad: "✕", unknown: "?" };
      return ({ items }) =>
        list.replaceChildren(
          ...items.map((item) => {
            const row = el("li", item.tone);
            const mark = el("span", "mark", marks[item.tone]);
            mark.setAttribute("aria-hidden", "true");
            const text = el("span", "what");
            text.append(el("strong", "", item.label));
            if (item.detail) text.append(el("span", "faint", item.detail));
            row.append(mark, text, el("span", "state", item.state));
            return row;
          }),
        );
    },

    countdown(node) {
      let slot = null;
      const big = el("p", "big");
      const under = el("p", "faint");
      node.append(big, under);
      function show() {
        const left = slot.at * 1000 - Date.now();
        const minutes = Math.floor(Math.abs(left) / 60_000);
        const [days, hours] = [Math.floor(minutes / 1440), Math.floor((minutes % 1440) / 60)];
        const some = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
        const text = days ? some(days, "day") : hours ? some(hours, "hour") : some(minutes, "minute");
        big.replaceChildren(el("strong", "", text), el("span", "", left < 0 ? "ago" : "to go"));
        under.textContent = [slot.title, slot.date].filter(Boolean).join(" · ");
      }
      const tick = setInterval(() => {
        if (node.isConnected) show();
        else if (slot) clearInterval(tick);
      }, 30_000);
      return (next) => {
        slot = next;
        show();
      };
    },
  };

  // ───────────── a line with ranges ─────────────

  const DAY = 86_400;
  const RANGES = [
    ["1D", DAY, "one day"], ["1W", 7 * DAY, "a week"], ["1M", 31 * DAY, "a month"],
    ["3M", 92 * DAY, "three months"], ["1Y", 367 * DAY, "a year"], ["All", Infinity, "all of it"],
  ];

  function chart(node, id, tools) {
    const read = el("p", "read");
    const plot = el("div", "plot");
    plot.tabIndex = 0;
    plot.setAttribute("role", "img");
    const picture = svg("svg", { preserveAspectRatio: "none", viewBox: "0 0 100 100" });
    const area = svg("path", { class: "area" });
    const line = svg("path", { class: "line", "vector-effect": "non-scaling-stroke" });
    picture.append(area, line);
    const [dot, rule] = [el("span", "dot"), el("span", "rule")];
    const [high, low] = [el("span", "high"), el("span", "low")];
    plot.append(picture, rule, dot, high, low);
    const ends = el("p", "ends");
    const pick = el("div", "ranges");
    pick.setAttribute("role", "group");
    pick.setAttribute("aria-label", "How far back");
    node.classList.add("trend");
    node.append(read, plot, ends, pick);

    let all = [];
    let money = "";
    let points = [];
    let scale = [0, 1];
    let range = null;
    let at = null;
    let name = "";

    const span = () => all.at(-1)[0] - all[0][0];
    // A range is worth picking when it has more than a stroke in it, and the
    // longest one is all there is.
    function offered() {
      const reach = ([, seconds]) => all.filter(([t]) => t >= all.at(-1)[0] - seconds).length;
      const whole = RANGES.at(-1);
      const some = RANGES.slice(0, -1).filter((one) => one[1] < span() * 1.1 && reach(one) > 3);
      return some.at(-1)?.[1] > span() * 0.95 ? some : [...some, whole];
    }
    const when = (seconds, short) => {
      const date = new Date(seconds * 1000);
      const width = points.at(-1)[0] - points[0][0];
      const day = { month: "short", day: "numeric" };
      if (width > 300 * DAY) day.year = "numeric";
      if (width <= 1.5 * DAY && short) return date.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
      const text = date.toLocaleDateString("en-US", day);
      if (width > 40 * DAY || short) return text;
      return `${text}, ${date.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}`;
    };
    const place = ([t, value]) => {
      const [from, to] = [points[0][0], points.at(-1)[0]];
      return [
        to === from ? 0 : ((t - from) / (to - from)) * 100,
        94 - ((value - scale[0]) / (scale[1] - scale[0])) * 80,
      ];
    };
    function show() {
      const n = Math.min(at ?? points.length - 1, points.length - 1);
      const [x, y] = place(points[n]);
      for (const mark of [dot, rule]) mark.style.left = `${x}%`;
      dot.style.top = `${y}%`;
      rule.hidden = at === null;
      const words = RANGES.find(([key]) => key === range)?.[2];
      // The price has its own line and the rest the one below, however wide
      // the card is, so the plot stays put while the pointer reads it.
      const about = el("span", "about");
      if (points[0][1] > 0) {
        about.append(change((points[n][1] / points[0][1] - 1) * 100));
      }
      const note = at === null ? (range === "All" ? "" : `in ${words}`) : when(points[n][0], false);
      about.append(el("span", "faint", note));
      read.replaceChildren(el("strong", "", said(points[n][1], money)), about);
    }
    function draw() {
      const choices = offered();
      if (!choices.some(([key]) => key === range)) range = choices.at(-1)?.[0] ?? "All";
      const seconds = RANGES.find(([key]) => key === range)[1];
      points = all.filter(([t]) => t >= all.at(-1)[0] - seconds);
      const values = points.map(([, value]) => value);
      let [least, most] = [Math.min(...values), Math.max(...values)];
      high.textContent = said(most, money);
      low.textContent = said(least, money);
      if (least === most) [least, most] = [least - 1, most + 1];
      scale = [least, most];
      const path = points.map((p) => place(p).map((c) => c.toFixed(2)).join(" ")).join("L");
      line.setAttribute("d", `M${path}`);
      area.setAttribute("d", `M0 100L${path}L100 100Z`);
      ends.replaceChildren(
        el("span", "", when(points[0][0], true)), el("span", "", when(points.at(-1)[0], true)),
      );
      plot.setAttribute(
        "aria-label",
        `${name}: from ${said(values[0], money)} (${when(points[0][0], true)}) to ` +
          `${said(values.at(-1), money)}. Lowest ${said(Math.min(...values), money)}, highest ` +
          `${said(Math.max(...values), money)}. Arrow keys read each point.`,
      );
      pick.hidden = choices.length < 2;
      pick.replaceChildren(
        ...choices.map(([key, , words]) => {
          const button = el("button", "", key);
          button.type = "button";
          button.title = words[0].toUpperCase() + words.slice(1);
          button.setAttribute("aria-pressed", key === range);
          button.addEventListener("click", () => {
            range = key;
            at = null;
            tools.pick(id, key);
            draw();
            [...pick.children].find((other) => other.textContent === key)?.focus();
          });
          return button;
        }),
      );
      show();
    }
    plot.addEventListener("pointermove", (event) => {
      const box = plot.getBoundingClientRect();
      const share = Math.min(Math.max((event.clientX - box.left) / box.width, 0), 1);
      const wanted = points[0][0] + share * (points.at(-1)[0] - points[0][0]);
      let best = 0;
      points.forEach(([t], n) => {
        if (Math.abs(t - wanted) < Math.abs(points[best][0] - wanted)) best = n;
      });
      at = best;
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
      at = Math.min(Math.max((at ?? points.length - 1) + by, 0), points.length - 1);
      show();
    });
    return (next, sheet, label) => {
      all = next.points;
      money = next.money;
      name = label;
      range ??= sheet.edits?.picks?.[id] ?? "1M";
      draw();
    };
  }

  // ───────────── currencies ─────────────

  function converter(node, id, tools) {
    const names = new Intl.DisplayNames(["en"], { type: "currency", fallback: "code" });
    const amount = el("input");
    amount.type = "text";
    amount.inputMode = "decimal";
    amount.maxLength = 15;
    amount.setAttribute("aria-label", "Amount");
    const [from, to] = [el("select"), el("select")];
    from.setAttribute("aria-label", "From");
    to.setAttribute("aria-label", "To");
    const swap = el("button", "", "⇄");
    swap.type = "button";
    swap.title = "The other way around";
    swap.setAttribute("aria-label", swap.title);
    const given = el("div", "given");
    given.append(amount, from, swap, to);
    const result = el("p", "big");
    result.setAttribute("aria-live", "polite");
    const under = el("p", "faint");
    node.append(given, result, under);

    let rates = new Map();
    let date = "";
    let codes = "";
    function show() {
      const n = Number(amount.value.replaceAll(",", ""));
      const rate = rates.get(to.value) / rates.get(from.value);
      const ok = amount.value.trim() !== "" && Number.isFinite(n);
      // As it is written for money: 92.35, not 92.3476.
      const value = Math.abs(n * rate) >= 1 ? Math.round(n * rate * 100) / 100 : n * rate;
      result.replaceChildren(el("strong", "", ok ? said(value, to.value) : "–"));
      under.textContent =
        `1 ${from.value} = ${Number(rate.toPrecision(6)).toLocaleString("en-US", { maximumFractionDigits: 6 })} ` +
        `${to.value} · reference rate of ${date}`;
    }
    const chosen = () => {
      show();
      tools.pick(id, [amount.value, from.value, to.value].join(" "));
    };
    amount.addEventListener("input", show);
    for (const field of [amount, from, to]) field.addEventListener("change", chosen);
    swap.addEventListener("click", () => {
      [from.value, to.value] = [to.value, from.value];
      chosen();
    });
    return (next, sheet) => {
      rates = new Map([[next.base, 1], ...next.rates]);
      date = next.date;
      const all = [...rates.keys()];
      if (codes !== all.join()) {
        const first = !codes;
        codes = all.join();
        const had = [from.value, to.value];
        for (const list of [from, to]) {
          list.replaceChildren(
            ...all.map((code) => {
              const option = el("option", "", code);
              option.value = code;
              option.title = names.of(code);
              return option;
            }),
          );
        }
        const kept = first ? (sheet.edits?.picks?.[id] ?? "").split(" ") : ["", ...had];
        if (first) amount.value = kept.length === 3 ? kept[0] : "100";
        from.value = rates.has(kept.at(-2)) ? kept.at(-2) : all[0];
        to.value = rates.has(kept.at(-1)) ? kept.at(-1) : (all[1] ?? all[0]);
      }
      show();
    };
  }

  // ───────────── the user's own lists ─────────────

  const push = (text, run, title = "") => {
    const button = el("button", "", text);
    button.type = "button";
    if (title) {
      button.title = title;
      button.setAttribute("aria-label", title);
    }
    button.addEventListener("click", () => run(button));
    return button;
  };

  // A box that hands on what is typed and is empty again once it is saved.
  function entry(hint, label, save, word = "Add") {
    const form = el("form", "entry");
    const input = el("input");
    input.type = "text";
    input.maxLength = 300;
    input.placeholder = hint;
    input.setAttribute("aria-label", label);
    const go = el("button", "", word);
    go.setAttribute("aria-label", label);
    form.append(input, go);
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const text = input.value.trim();
      if (text && (await save(text)) && input.value.trim() === text) input.value = "";
    });
    return { form, input };
  }

  function log(node, id, tools) {
    let slot = null;
    const big = el("p", "big");
    big.setAttribute("aria-live", "polite");
    const track = el("div", "track");
    const fill = el("span");
    track.append(fill);
    const taps = el("div", "taps");
    const typed = entry("", "What to add", (text) => tools.touch(slot.at, { what: "add", text }));
    const last = el("p", "last");
    const words = el("span", "faint");
    const back = push("Undo", () => tools.touch(slot.at, { what: "untap" }), "Take the newest entry back");
    last.append(words, back);
    node.append(big, track, taps, typed.form, last);
    let labels = "";
    return (next) => {
      slot = next;
      big.replaceChildren(el("strong", "", slot.total), el("span", "", slot.detail));
      track.hidden = slot.share === null;
      fill.style.width = `${Math.min(slot.share ?? 0, 1) * 100}%`;
      track.classList.toggle("whole", (slot.share ?? 0) >= 1);
      typed.input.placeholder = slot.hint;
      // The buttons stay, so that a second tap finds the same one.
      if (labels !== slot.taps.join("\n")) {
        labels = slot.taps.join("\n");
        taps.replaceChildren(
          ...slot.taps.map((label, tap) => push(label, () => tools.touch(slot.at, { what: "tap", tap }))),
        );
      }
      taps.hidden = !slot.taps.length;
      last.hidden = !slot.last;
      words.textContent = slot.last;
    };
  }

  function finder(node, id, tools) {
    let slot = null;
    const tabs = el("div", "tabs");
    tabs.setAttribute("role", "group");
    tabs.setAttribute("aria-label", "Show only");
    const input = el("input");
    input.type = "search";
    input.maxLength = 200;
    input.placeholder = "Search";
    input.setAttribute("aria-label", "Search in this");
    const count = el("span", "faint");
    count.setAttribute("aria-live", "polite");
    node.append(tabs, input, count);
    let wait = null;
    const find = (tab) => {
      clearTimeout(wait);
      tools.find(tab, input.value.trim());
    };
    input.addEventListener("input", () => {
      clearTimeout(wait);
      wait = setTimeout(() => find(slot.tab), 200);
    });
    let names = "";
    return (next) => {
      slot = next;
      if (document.activeElement !== input) input.value = slot.text;
      input.hidden = !slot.search;
      tabs.hidden = !slot.tabs.length;
      if (names !== slot.tabs.join("\n")) {
        names = slot.tabs.join("\n");
        tabs.replaceChildren(
          ...["", ...slot.tabs].map((tab) => {
            const button = push(tab || "All", () => find(tab));
            button.dataset.tab = tab;
            return button;
          }),
        );
      }
      for (const button of tabs.children) {
        button.setAttribute("aria-pressed", button.dataset.tab === slot.tab);
      }
      count.textContent = slot.text || slot.tab ? `${slot.found} found` : "";
    };
  }

  // ───────────── a kanban board ─────────────

  function kanban(node, id, tools) {
    const lanes = el("div", "lanes");
    const note = el("p", "faint");
    node.append(lanes, note);
    let slot = null;
    let shown = []; // the lanes as they are drawn, moved cards and all
    let moving = null;
    let focus = null;

    const laneOf = (key) => shown.findIndex((lane) => lane.cards.some((card) => card.key === key));
    async function move(key, lane, before = null) {
      const from = laneOf(key);
      const to = shown.findIndex((one) => one.name === lane);
      if (from < 0 || to < 0) return;
      // Dropped where it was.
      const cards = shown[from].cards;
      const at = cards.findIndex((card) => card.key === key);
      if (from === to && (!slot.own || before === key || (cards[at + 1]?.key ?? null) === before)) return;
      focus = key;
      await tools.touch(slot.at, { what: "move", key, lane, before });
    }

    // Dragged with the pointer: the card goes along, a line shows where it
    // lands.
    function grab(event, face, card) {
      if (event.button || event.target.closest("button")) return;
      const start = { x: event.clientX, y: event.clientY };
      const box = face.getBoundingClientRect();
      const mark = el("li", "mark");
      let ghost = null;
      let drop = null;
      const steer = (move) => {
        const [dx, dy] = [move.clientX - start.x, move.clientY - start.y];
        if (!ghost) {
          if (Math.hypot(dx, dy) < 6) return;
          moving = card.key;
          ghost = face.cloneNode(true);
          ghost.classList.add("ghost");
          ghost.style.width = `${box.width}px`;
          node.append(ghost);
          face.classList.add("lifted");
        }
        const home = node.getBoundingClientRect();
        // The sheet may be scaled, its insides are not.
        const scale = home.width / node.offsetWidth || 1;
        ghost.style.transform = `translate(${(box.left - home.left + dx) / scale}px, ${(box.top - home.top + dy) / scale}px)`;
        const under = [...lanes.children].find((lane) => {
          const place = lane.getBoundingClientRect();
          return move.clientX >= place.left && move.clientX <= place.right;
        });
        drop = null;
        mark.remove();
        if (!under) return;
        const cards = [...under.querySelectorAll("li.card")].filter((one) => one !== face);
        const next = slot.own && cards.find((one) => {
          const place = one.getBoundingClientRect();
          return move.clientY < place.top + place.height / 2;
        });
        under.querySelector("ul").insertBefore(mark, next || null);
        drop = { lane: under.dataset.lane, before: next ? next.dataset.key : null };
      };
      const end = (done) => {
        removeEventListener("pointermove", steer);
        removeEventListener("pointerup", up);
        removeEventListener("pointercancel", stop);
        removeEventListener("keydown", escape, true);
        ghost?.remove();
        mark.remove();
        face.classList.remove("lifted");
        moving = null;
        if (done && drop) move(card.key, drop.lane, drop.before);
        else if (ghost) show();
      };
      const up = () => end(true);
      const stop = () => end(false);
      const escape = (key) => {
        if (key.key !== "Escape" || !ghost) return;
        key.stopPropagation();
        stop();
      };
      addEventListener("pointermove", steer);
      addEventListener("pointerup", up);
      addEventListener("pointercancel", stop);
      addEventListener("keydown", escape, true);
    }

    function keys(event, card) {
      if (event.target !== event.currentTarget) return;
      const lane = laneOf(card.key);
      const cards = shown[lane].cards;
      const at = cards.findIndex((one) => one.key === card.key);
      const go = {
        ArrowLeft: () => lane > 0 && move(card.key, shown[lane - 1].name),
        ArrowRight: () => lane < shown.length - 1 && move(card.key, shown[lane + 1].name),
        ArrowUp: () => slot.own && at > 0 && move(card.key, shown[lane].name, cards[at - 1].key),
        ArrowDown: () =>
          slot.own && at < cards.length - 1 && move(card.key, shown[lane].name, cards[at + 2]?.key ?? null),
        Delete: () => slot.own && tools.touch(slot.at, { what: "drop", key: card.key }),
      }[event.key];
      if (!go) return;
      event.preventDefault();
      event.stopPropagation();
      go();
    }

    function draw(card) {
      const face = el("li", "card");
      face.tabIndex = 0;
      face.dataset.key = card.key;
      face.setAttribute("aria-label", [card.title, card.detail, card.value].filter(Boolean).join(", "));
      face.title = "Drag it, or move it with the arrow keys";
      face.append(el("strong", "", card.title));
      if (card.detail) face.append(el("span", "faint", card.detail));
      if (card.value) face.append(el("span", "value", card.value));
      if (slot.own) {
        face.append(push("×", () => tools.touch(slot.at, { what: "drop", key: card.key }), `Take off ${card.title}`));
      }
      face.addEventListener("pointerdown", (event) => grab(event, face, card));
      face.addEventListener("keydown", (event) => keys(event, card));
      return face;
    }

    const boxes = new Map(); // lane -> its box to add a card
    function adding(name) {
      if (!boxes.has(name)) {
        boxes.set(name, entry("Add a card", `Add a card to ${name}`, (text) => {
          focus = null;
          return tools.touch(slot.at, { what: "add", text, lane: name });
        }, "+"));
      }
      return boxes.get(name).form;
    }

    function show() {
      const typing = lanes.contains(document.activeElement) && document.activeElement.matches("input")
        ? document.activeElement : null;
      const caret = typing?.selectionStart;
      const card = lanes.contains(document.activeElement) && document.activeElement.dataset.key;
      const across = lanes.scrollLeft;
      lanes.replaceChildren(
        ...shown.map((lane) => {
          const column = el("section", "lane");
          column.dataset.lane = lane.name;
          const top = el("h4", "", lane.name);
          top.append(el("span", "faint", String(lane.cards.length)));
          const list = el("ul");
          list.append(...lane.cards.map(draw));
          column.append(top, list);
          if (slot.own) column.append(adding(lane.name));
          return column;
        }),
      );
      lanes.scrollLeft = across;
      const wanted = focus ?? card;
      if (typing?.isConnected) {
        typing.focus();
        typing.setSelectionRange(caret, caret);
      } else if (wanted) {
        [...lanes.querySelectorAll("li.card")].find((one) => one.dataset.key === wanted)?.focus();
      }
      focus = null;
    }

    return (next, sheet) => {
      slot = next;
      const carried = slot.own ? {} : (sheet.edits?.carried?.[slot.at] ?? {});
      shown = slot.lanes.map((lane) => ({ name: lane.name, cards: [] }));
      let moved = 0;
      for (const lane of slot.lanes) {
        for (const card of lane.cards) {
          const to = shown.find((one) => one.name === carried[card.key]);
          if (to && to.name !== lane.name) moved += 1;
          (to ?? shown.find((one) => one.name === lane.name)).cards.push(card);
        }
      }
      note.hidden = slot.own;
      const count = moved === 1 ? "1 card is" : `${moved} cards are`;
      note.textContent = moved
        ? `${count} moved only on this sheet. Nothing changed in ${slot.source}.`
        : `Moving a card changes only this sheet, not ${slot.source}.`;
      if (!moving) show();
    };
  }

  // ───────────── the piece ─────────────

  function build(id, tools) {
    const node = el("div");
    let kind = "";
    let draw = null;
    let shown = "";
    return {
      node,
      update({ piece }, sheet, label) {
        const key = JSON.stringify([piece, label, piece.kind === "kanban" && sheet.edits?.carried]);
        if (key === shown) return;
        shown = key;
        if (kind !== piece.kind) {
          kind = piece.kind;
          node.replaceChildren();
          // "log" is what the view of log files is called.
          node.className = `piece ${kind === "log" ? "tally" : kind}`;
          draw = kinds[kind]?.(node, id, tools);
        }
        draw?.(piece, sheet, label);
      },
    };
  }

  window.AlwaysBotPieces = { build };
})();
