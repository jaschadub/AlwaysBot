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

  // Tabs.
  const views = {
    activity: { tab: $("tab-activity"), panel: $("activity"), load: loadActivity },
    known: { tab: $("tab-known"), panel: $("known"), load: () => window.trustKnown?.load() },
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
  async function loadActivity() {
    const list = $("activity-list");
    let rows;
    try {
      rows = await invoke("activity_list", { today });
    } catch (error) {
      say(String(error), true);
      return;
    }
    if (rows.length === 0) {
      list.replaceChildren(
        el("p", "empty", today ? "Nothing on your behalf today." : "Nothing recorded yet."),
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
      const head = el("p", "head");
      head.append(el("span", "time", row.at), el("span", "kind", row.kind), el("span", "what", row.what));
      item.append(head);
      if (row.target) item.append(el("p", "target", row.target));
      const meta = el("p", "meta");
      const reach = el("span", row.left ? "reach left" : "reach", row.reach);
      meta.append(reach);
      if (row.brain) meta.append(el("span", "brain", row.brain));
      meta.append(el("span", "allowed", row.allowed_by));
      item.append(meta);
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

  window.trustSay = say;
  window.trustEl = el;
  window.addEventListener("focus", () => {
    if (!views.activity.panel.hidden) loadActivity();
  });

  const wanted = new URLSearchParams(location.search).get("view");
  show(wanted === "known" ? "known" : "activity");
})();
