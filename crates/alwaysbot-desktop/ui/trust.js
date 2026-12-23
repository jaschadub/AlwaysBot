// The window with the activity log and what the bot knows about the user.
// Rust reads and changes everything; this page draws rows as plain text
// (never as markup) and sends back which button was pressed.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const $ = (id) => document.getElementById(id);
  const status = $("status");
  let statusTimer = 0;
  let today = true;

  function say(text, trouble = false) {
    clearTimeout(statusTimer);
    status.textContent = text;
    status.classList.toggle("trouble", trouble);
    status.hidden = false;
    statusTimer = setTimeout(() => (status.hidden = true), 6000);
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function button(text, className, title) {
    const node = el("button", className, text);
    node.type = "button";
    if (title) node.title = title;
    return node;
  }

  const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;

  // A long path shortened to start at the home folder.
  const tidyPath = (path) => path.replace(/^\/home\/[^/]+|^\/Users\/[^/]+/, "~");

  // Long text shows three lines; a click (or Enter) shows the rest.
  function clamped(className, text) {
    const node = el("p", `${className} clamp`, text);
    node.tabIndex = 0;
    node.title = "Show all";
    const flip = () => {
      node.classList.toggle("open");
      node.title = node.classList.contains("open") ? "Show less" : "Show all";
    };
    node.addEventListener("click", flip);
    node.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        flip();
      }
    });
    // Only text that is cut short needs the toggle.
    requestAnimationFrame(() => {
      if (node.scrollHeight <= node.clientHeight + 1) {
        node.classList.add("short");
        node.removeAttribute("tabindex");
        node.removeAttribute("title");
      }
    });
    return node;
  }

  // Tabs.
  const views = {
    activity: { tab: $("tab-activity"), panel: $("activity"), load: loadActivity },
    known: { tab: $("tab-known"), panel: $("known"), load: () => loadKnown() },
  };
  function show(name) {
    if (!views[name]) name = "activity";
    for (const [key, view] of Object.entries(views)) {
      const on = key === name;
      view.tab.setAttribute("aria-selected", String(on));
      view.panel.hidden = !on;
    }
    views[name].load();
  }
  for (const [key, view] of Object.entries(views)) {
    view.tab.addEventListener("click", () => show(key));
  }
  listen("trust-view", (event) => show(event.payload));

  // The activity log.
  let activityRows = [];

  async function loadActivity() {
    try {
      activityRows = await invoke("activity_list", { today });
    } catch (error) {
      say(String(error), true);
      return;
    }
    // The kinds seen so far become choices in the filter.
    const pick = $("activity-kind");
    const chosen = pick.value;
    const kinds = [...new Set(activityRows.map((row) => row.kind))].sort();
    pick.replaceChildren(
      new Option("All kinds", ""),
      new Option("Only what left this computer", "left"),
      ...kinds.map((kind) => new Option(kind.charAt(0).toUpperCase() + kind.slice(1), kind)),
    );
    pick.value = [...pick.options].some((o) => o.value === chosen) ? chosen : "";
    drawActivity();
  }

  function drawActivity() {
    const list = $("activity-list");
    const filter = $("activity-kind").value;
    const rows = activityRows.filter((row) =>
      filter === "" ? true : filter === "left" ? row.left : row.kind === filter,
    );
    const left = activityRows.filter((row) => row.left).length;
    const span = today ? "today" : "kept";
    $("activity-summary").textContent =
      activityRows.length === 0
        ? ""
        : `${plural(activityRows.length, "thing", "things")} ${span}` +
          (left ? `, ${left} left this computer` : ", all on this computer");
    $("activity-summary").classList.toggle("has-left", left > 0);
    if (rows.length === 0) {
      list.replaceChildren(
        el(
          "p",
          "empty",
          activityRows.length
            ? "Nothing of that kind."
            : today
              ? "Nothing on your behalf today."
              : "Nothing recorded yet.",
        ),
      );
      return;
    }
    const out = [];
    let day = null;
    let group = null;
    for (const row of rows) {
      if (row.day !== day) {
        day = row.day;
        out.push(el("h2", "day", day));
        group = el("ol", "entries");
        out.push(group);
      }
      const item = el("li", row.private ? "entry private" : "entry");
      item.dataset.kind = row.kind;
      item.append(el("span", "time", row.at));
      const body = el("div", "body");
      const what = el("p", "what");
      what.append(el("span", "", row.what));
      if (row.target) what.append(el("span", "target", row.target));
      body.append(what);
      const meta = el("p", "meta");
      meta.append(el("span", "kind", row.kind));
      // Only a message that left this computer is marked; staying home is
      // the usual case and says nothing.
      if (row.left) meta.append(el("span", "reach left", `sent to ${row.reach}`));
      if (row.brain) meta.append(el("span", "brain", row.brain));
      meta.append(el("span", "allowed", row.allowed_by));
      body.append(meta);
      item.append(body);
      group.append(item);
    }
    list.replaceChildren(...out);
  }

  function setRange(isToday) {
    today = isToday;
    $("show-today").setAttribute("aria-pressed", String(isToday));
    $("show-all").setAttribute("aria-pressed", String(!isToday));
    loadActivity();
  }
  $("show-today").addEventListener("click", () => setRange(true));
  $("show-all").addEventListener("click", () => setRange(false));
  $("activity-kind").addEventListener("change", drawActivity);
  $("clear").addEventListener("click", () => {
    $("confirm-clear").hidden = false;
    $("clear-no").focus();
  });
  $("clear-no").addEventListener("click", () => ($("confirm-clear").hidden = true));
  $("clear-yes").addEventListener("click", async () => {
    $("confirm-clear").hidden = true;
    try {
      const count = await invoke("activity_clear");
      say(count === 1 ? "Deleted 1 entry." : `Deleted ${count} entries.`);
    } catch (error) {
      say(String(error), true);
    }
    loadActivity();
  });

  // What the bot knows about the user: one folding section per kind, each
  // item with where it came from, to change or delete.

  // Short names for the jump list, and the sections that start folded
  // (long, old, or rarely looked at).
  const SHORT = {
    suggested: "Suggestions",
    fact: "Facts",
    learned: "Learned",
    open: "Open",
    lesson: "Lessons",
    topic: "Topics",
    done: "Done",
    summary: "Older",
    standing: "Tool answers",
    setting: "Settings",
    tidied: "Tidied away",
  };
  const HINT = {
    fact: "Sent with your messages so the bot knows you.",
    learned: "Noted after a conversation.",
    open: "Unfinished things the bot will bring up.",
    lesson: "Notes the bot wrote for itself after something went wrong.",
    topic: "Subjects to pick up again.",
    summary: "Written by older versions.",
    tidied: "Taken out by a tidy-up; kept 30 days so you can put them back.",
  };
  const FOLDED = new Set(["done", "summary", "tidied"]);
  const opened = new Map();
  let knownItems = [];

  async function loadKnown() {
    try {
      knownItems = await invoke("known_list");
    } catch (error) {
      say(String(error), true);
      return;
    }
    drawKnown();
  }

  function drawKnown() {
    const list = $("known-list");
    const jump = $("known-jump");
    const find = $("known-find").value.trim().toLowerCase();
    $("known-count").textContent = knownItems.length ? plural(knownItems.length, "item", "items") : "";
    if (knownItems.length === 0) {
      jump.replaceChildren();
      list.replaceChildren(el("p", "empty", "Nothing is kept about you."));
      return;
    }
    const shown = find
      ? knownItems.filter((item) => `${item.text} ${item.source}`.toLowerCase().includes(find))
      : knownItems;
    const groups = [];
    for (const item of shown) {
      let group = groups.at(-1);
      if (!group || group.key !== item.group) {
        group = { key: item.group, heading: item.heading, items: [] };
        groups.push(group);
      }
      group.items.push(item);
    }
    jump.replaceChildren(
      ...groups.map((group) => {
        const link = button("", `chip chip-${group.key}`);
        link.append(el("span", "", SHORT[group.key] || group.heading), el("b", "", String(group.items.length)));
        link.addEventListener("click", () => {
          const section = $(`known-${group.key}`);
          if (section.tagName === "DETAILS") section.open = true;
          section.scrollIntoView({ block: "start", behavior: "smooth" });
        });
        return link;
      }),
    );
    if (groups.length === 0) {
      list.replaceChildren(el("p", "empty", "Nothing matches."));
      return;
    }
    list.replaceChildren(...groups.map((group) => (group.key === "suggested" ? suggestions(group) : section(group, find))));
  }
  $("known-find").addEventListener("input", drawKnown);

  // The tidy-up's suggestions: a box of its own at the top, each with
  // Keep and Take out, and both for all at once.
  function suggestions(group) {
    const box = el("section", "suggestions");
    box.id = "known-suggested";
    const head = el("div", "suggest-head");
    const words = el("div", "");
    words.append(
      el("h2", "", `A tidy-up suggests taking out ${plural(group.items.length, "item", "items")}`),
      el("p", "hint", "Nothing goes unless you say so. Keep one and it is not suggested again."),
    );
    head.append(words);
    if (group.items.length > 1) {
      const all = el("div", "actions");
      const keepAll = button("Keep all", "", "Keep every suggestion");
      const takeAll = button("Take all out", "danger", "Take every one out; each can be put back for 30 days");
      keepAll.addEventListener("click", () => actAll("known_restore", group.items));
      takeAll.addEventListener("click", () => actAll("known_accept", group.items));
      all.append(keepAll, takeAll);
      head.append(all);
    }
    box.append(head);
    const ul = el("ul", "items");
    for (const item of group.items) {
      const row = el("li", "item");
      const main = el("div", "main");
      main.append(clamped("text", item.text));
      const why = el("p", "meta");
      why.append(el("span", "kind-tag", item.label.includes("note") ? "Lesson" : "Fact"), el("span", "", item.reason || ""));
      why.title = item.source;
      main.append(why);
      const actions = el("div", "actions");
      const keep = button("Keep", "", "Keep it; no tidy-up suggests it again");
      const take = button("Take out", "danger", "Take it out; it can be put back for 30 days");
      keep.addEventListener("click", () => act("known_restore", { id: item.id }));
      take.addEventListener("click", () => act("known_accept", { id: item.id }));
      actions.append(keep, take);
      row.append(main, actions);
      ul.append(row);
    }
    box.append(ul);
    return box;
  }

  function section(group, finding) {
    const details = el("details", `section ${group.key}`);
    details.id = `known-${group.key}`;
    details.open = finding ? true : (opened.get(group.key) ?? !FOLDED.has(group.key));
    details.addEventListener("toggle", () => {
      if (!finding) opened.set(group.key, details.open);
    });
    const summary = el("summary", "");
    summary.append(el("span", "title", group.heading), el("span", "count", String(group.items.length)));
    details.append(summary);
    if (HINT[group.key]) details.append(el("p", "hint", HINT[group.key]));
    const ul = el("ul", "items");
    for (const item of group.items) ul.append(knownItem(item));
    details.append(ul);
    // Where copies are kept, said once for the section, not on every row.
    const copies = [...new Set(group.items.flatMap((item) => item.copies))];
    if (copies.length) {
      details.append(el("p", "kept", `Also kept in ${copies.map(tidyPath).join(" and ")}`));
    }
    return details;
  }

  function knownItem(item) {
    const row = el("li", "item");
    const main = el("div", "main");
    const text = clamped("text", item.text);
    main.append(text);
    const meta = el("p", "meta");
    meta.title = item.source;
    if (item.pinned === true) meta.append(el("span", "pin", "pinned"));
    meta.append(el("span", "", [item.label, item.date].filter(Boolean).join(" · ")));
    if (item.quote) meta.append(el("span", "quote", `“${item.quote}”`));
    if (item.edit_hint === "none" && item.reason) meta.append(el("span", "", item.reason));
    main.append(meta);
    const actions = el("div", "actions");
    row.append(main, actions);

    if (item.edit_hint === "none") {
      // Taken out by a tidy-up: it can only be put back or deleted for good.
      const back = button("Put back", "");
      back.addEventListener("click", () => act("known_restore", { id: item.id }));
      const gone = button("Delete", "quiet danger", "Delete this kept copy for good");
      gone.addEventListener("click", () => confirmDelete(actions, item));
      actions.append(back, gone);
      return row;
    }

    const edit = button(item.edit_hint === "always-never" ? "Switch" : "Edit", "quiet");
    actions.append(edit);
    if (item.pinned !== null && item.pinned !== undefined) {
      const pin = button(
        item.pinned ? "Unpin" : "Pin",
        "quiet",
        item.pinned ? "Look it up only when a message matches it" : "Send it with every message",
      );
      pin.addEventListener("click", () => act("known_pin", { id: item.id, pinned: !item.pinned }));
      actions.append(pin);
    }
    const remove = button("Delete", "quiet danger", "Delete it everywhere it is kept");
    remove.addEventListener("click", () => confirmDelete(actions, item));
    actions.append(remove);

    edit.addEventListener("click", async () => {
      if (item.edit_hint === "always-never") {
        const now = item.text.includes("without asking") && item.text.includes("runs");
        await act("known_edit", { id: item.id, text: now ? "never" : "always" });
        return;
      }
      const box = document.createElement("textarea");
      box.rows = 2;
      box.value = item.text.replace(/^Where you are: /, "");
      box.setAttribute("aria-label", "New words");
      const save = button("Save", "");
      const cancel = button("Cancel", "quiet");
      const editing = el("div", "actions");
      editing.append(save, cancel);
      main.replaceChildren(box, meta);
      actions.replaceWith(editing);
      box.focus();
      cancel.addEventListener("click", loadKnown);
      save.addEventListener("click", () => act("known_edit", { id: item.id, text: box.value }));
      box.addEventListener("keydown", (event) => {
        if (event.key === "Enter" && !event.shiftKey) {
          event.preventDefault();
          save.click();
        } else if (event.key === "Escape") {
          loadKnown();
        }
      });
    });
    return row;
  }

  function confirmDelete(actions, item) {
    const confirm = el("div", "confirm");
    confirm.append(el("p", "", "Delete this everywhere it is kept? This cannot be undone."));
    const yes = button("Delete", "danger");
    const no = button("Keep", "");
    confirm.append(yes, no);
    actions.closest(".item").append(confirm);
    actions.hidden = true;
    no.focus();
    no.addEventListener("click", loadKnown);
    yes.addEventListener("click", () => act("known_delete", { id: item.id }));
  }

  async function act(command, args) {
    try {
      const said = await invoke(command, args);
      say(said.charAt(0).toUpperCase() + said.slice(1) + ".");
    } catch (error) {
      say(String(error), true);
    }
    loadKnown();
  }

  async function actAll(command, items) {
    let done = 0;
    for (const item of items) {
      try {
        await invoke(command, { id: item.id });
        done += 1;
      } catch (error) {
        say(String(error), true);
        break;
      }
    }
    if (done === items.length) {
      say(command === "known_accept" ? `Took out ${plural(done, "item", "items")}.` : `Kept ${plural(done, "item", "items")}.`);
    }
    loadKnown();
  }

  window.addEventListener("focus", () => {
    if (!views.activity.panel.hidden) loadActivity();
  });

  const wanted = new URLSearchParams(location.search).get("view");
  show(wanted === "known" ? "known" : "activity");
})();
