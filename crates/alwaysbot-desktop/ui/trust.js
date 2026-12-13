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

  // What the bot knows about the user: each item with where it came from,
  // to change or delete.
  async function loadKnown() {
    const list = $("known-list");
    let items;
    try {
      items = await invoke("known_list");
    } catch (error) {
      say(String(error), true);
      return;
    }
    if (items.length === 0) {
      list.replaceChildren(el("p", "empty", "Nothing is kept about you."));
      return;
    }
    const out = [];
    let heading = null;
    let group = null;
    for (const item of items) {
      if (item.heading !== heading) {
        heading = item.heading;
        out.push(el("h2", "section", heading));
        group = el("ul", "items");
        out.push(group);
      }
      group.append(knownItem(item));
    }
    list.replaceChildren(...out);
  }

  function knownItem(item) {
    const row = el("li", "item");
    const text = el("p", "text", item.text);
    const source = el("p", "source");
    source.append(el("span", "", item.source));
    for (const copy of item.copies) source.append(el("span", "", `also in ${copy}`));
    const actions = el("div", "actions");
    const deleteButton = el("button", "danger", "Delete");
    deleteButton.type = "button";
    deleteButton.title = "Delete it everywhere it is kept";
    if (item.pinned === true) {
      text.append(el("span", "pin", "pinned"));
    }
    if (item.edit_hint === "suggested") {
      // A tidy-up suggests taking it out; nothing goes until the user says so.
      const take = el("button", "danger", "Take out");
      take.type = "button";
      take.title = "Take it out; it can be put back for 30 days";
      take.addEventListener("click", () => act("known_accept", { id: item.id }));
      const keep = el("button", "", "Keep");
      keep.type = "button";
      keep.title = "Keep it; no tidy-up suggests it again";
      keep.addEventListener("click", () => act("known_restore", { id: item.id }));
      actions.append(keep, take);
      row.append(text, source, actions);
      return row;
    }
    if (item.edit_hint === "none") {
      // Taken out by a tidy-up: it can only be put back or deleted for good.
      const back = el("button", "", "Put back");
      back.type = "button";
      back.addEventListener("click", () => act("known_restore", { id: item.id }));
      actions.append(back, deleteButton);
      row.append(text, source, actions);
      deleteButton.title = "Delete this kept copy for good";
      deleteButton.addEventListener("click", () => act("known_delete", { id: item.id }));
      return row;
    }
    const editButton = el("button", "", item.edit_hint === "always-never" ? "Switch" : "Change");
    editButton.type = "button";
    actions.append(editButton);
    if (item.pinned !== null && item.pinned !== undefined) {
      const pinButton = el("button", "quiet", item.pinned ? "Unpin" : "Pin");
      pinButton.type = "button";
      pinButton.title = item.pinned
        ? "Look it up only when a message matches it"
        : "Send it with every message";
      pinButton.addEventListener("click", () =>
        act("known_pin", { id: item.id, pinned: !item.pinned }),
      );
      actions.append(pinButton);
    }
    actions.append(deleteButton);
    row.append(text, source, actions);

    editButton.addEventListener("click", async () => {
      if (item.edit_hint === "always-never") {
        const now = item.text.includes("without asking") && item.text.includes("runs");
        await act("known_edit", { id: item.id, text: now ? "never" : "always" });
        return;
      }
      const box = document.createElement("textarea");
      box.rows = 2;
      box.value = item.text.replace(/^Where you are: /, "");
      box.setAttribute("aria-label", "New words");
      const save = el("button", "", "Save");
      save.type = "button";
      const cancel = el("button", "quiet", "Cancel");
      cancel.type = "button";
      const editing = el("div", "actions");
      editing.append(save, cancel);
      row.replaceChildren(box, editing, source);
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

    deleteButton.addEventListener("click", () => {
      const confirm = el("div", "confirm");
      confirm.append(el("p", "", "Delete this everywhere it is kept? This cannot be undone."));
      const yes = el("button", "danger", "Delete");
      yes.type = "button";
      const no = el("button", "", "Keep");
      no.type = "button";
      confirm.append(yes, no);
      actions.replaceWith(confirm);
      no.focus();
      no.addEventListener("click", loadKnown);
      yes.addEventListener("click", () => act("known_delete", { id: item.id }));
    });
    return row;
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
  window.addEventListener("focus", () => {
    if (!views.activity.panel.hidden) loadActivity();
  });

  const wanted = new URLSearchParams(location.search).get("view");
  show(wanted === "known" ? "known" : "activity");
})();
