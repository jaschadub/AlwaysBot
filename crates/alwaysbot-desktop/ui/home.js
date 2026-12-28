// The Home page of the settings window: connects Home Assistant, picks what
// the bot may see and use, and what the pet reacts to. Every change is saved
// at once. Names come from Home Assistant and are only ever set as text.
(() => {
  const invoke = window.__TAURI__.core.invoke;
  const byId = (id) => document.getElementById(id);
  const address = byId("home_address");
  const token = byId("home_token");
  const connect = byId("home_connect");
  const said = byId("home_said");
  const search = byId("home_search");
  const list = byId("home_devices");
  const cold = byId("home_cold");
  const below = byId("home_below");
  const doorbell = byId("home_doorbell");
  const laundry = byId("home_laundry");
  let page = null;
  let asked = false;

  function tell(where, text, bad = false) {
    where.textContent = text;
    where.classList.toggle("bad", bad);
  }

  function make(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  async function pick(row, may, ask, controls) {
    for (const control of controls) control.disabled = true;
    try {
      await invoke("home_pick", { id: row.id, may, ask });
      row.may = may;
      row.ask = ask;
      tell(said, "Saved.");
    } catch (error) {
      tell(said, String(error), true);
    }
    for (const control of controls) control.disabled = false;
    return row;
  }

  function device(row) {
    const line = make("div", "home-device");
    line.dataset.words = `${row.name} ${row.room} ${row.id}`.toLowerCase();
    const about = make("div", "home-about");
    about.append(make("strong", "", row.name), make("small", "", row.now));
    about.title = row.id;
    const may = document.createElement("select");
    may.setAttribute("aria-label", `What the bot may do with ${row.name}`);
    for (const [value, label] of [
      ["off", "Off"],
      ["see", "See"],
      ["use", "Use"],
    ]) {
      if (value === "use" && !row.usable) continue;
      may.append(new Option(label, value));
    }
    line.append(about, may);
    const askLabel = make("label", "check home-ask");
    const ask = document.createElement("input");
    ask.type = "checkbox";
    askLabel.append(ask, " Ask me before every use");
    const always = make("small", "home-always", row.asks.length ? `Always asks: ${row.asks.join(", ")}` : "");
    line.append(askLabel, always);
    function show() {
      may.value = row.may;
      ask.checked = row.ask;
      askLabel.hidden = row.may !== "use";
      always.hidden = row.may !== "use" || !row.asks.length;
    }
    may.addEventListener("change", () => pick(row, may.value, ask.checked, [may, ask]).then(show));
    ask.addEventListener("change", () => pick(row, may.value, ask.checked, [may, ask]).then(show));
    show();
    return line;
  }

  function filter() {
    const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
    let any = false;
    for (const room of list.children) {
      let shown = false;
      for (const line of room.querySelectorAll(".home-device")) {
        line.hidden = !words.every((word) => line.dataset.words.includes(word));
        shown ||= !line.hidden;
      }
      room.hidden = !shown;
      any ||= shown;
    }
    byId("home_none").hidden = any;
  }

  // The devices that fit first in each list; anything else saved stays.
  function choices(select, rows, saved) {
    select.replaceChildren(new Option("Nothing", ""));
    for (const row of rows) {
      select.append(new Option(row.room ? `${row.name} (${row.room})` : row.name, row.id));
    }
    if (saved && !rows.some((row) => row.id === saved)) select.append(new Option(saved, saved));
    select.value = saved;
  }

  const kind = (row) => row.id.split(".")[0];

  function showBelow() {
    byId("home_below_row").hidden = !cold.value;
  }

  function show(next) {
    page = next;
    const connected = Boolean(page.url && page.token);
    address.value = page.url;
    token.value = "";
    token.placeholder = page.token ? "Saved; paste another to replace it" : "";
    connect.textContent = connected ? "Connect again" : "Connect";
    byId("home_forget").hidden = !page.url && !page.token;
    byId("home_devices_box").hidden = !connected || !page.devices.length;
    byId("home_reacts_box").hidden = !connected || Boolean(page.trouble);
    if (page.trouble) tell(said, page.trouble, true);
    else tell(said, connected ? `Connected to ${page.name || "your home"}.` : "");

    const rooms = new Map();
    for (const row of page.devices) {
      const name = row.room || "No room";
      if (!rooms.has(name)) rooms.set(name, []);
      rooms.get(name).push(row);
    }
    list.replaceChildren();
    for (const [name, rows] of rooms) {
      const room = make("div", "home-room");
      room.append(make("h3", "", name), ...rows.map(device));
      list.append(room);
    }
    filter();

    choices(cold, page.devices.filter((row) => row.thermometer), page.reacts.cold);
    const bells = page.devices.filter((row) => ["event", "binary_sensor", "input_boolean", "input_button"].includes(kind(row)));
    // Those that call themselves a doorbell come first.
    bells.sort((a, b) => /door ?bell/i.test(`${b.name} ${b.id}`) - /door ?bell/i.test(`${a.name} ${a.id}`));
    choices(doorbell, bells, page.reacts.doorbell);
    const washers = page.devices.filter((row) => ["sensor", "binary_sensor", "switch", "input_boolean", "input_select"].includes(kind(row)) && !row.thermometer);
    const washes = (row) => /wash|dry|laundry/i.test(`${row.name} ${row.id}`);
    washers.sort((a, b) => washes(b) - washes(a));
    choices(laundry, washers, page.reacts.laundry);
    const celsius = page.degrees.includes("C");
    byId("home_degrees").textContent = celsius ? "°C" : "°F";
    below.value = page.reacts.cold_below ?? (celsius ? 17 : 62);
    showBelow();
  }

  async function load() {
    tell(said, "Looking…");
    try {
      show(await invoke("home_page"));
    } catch (error) {
      tell(said, String(error), true);
    }
  }

  connect.addEventListener("click", async () => {
    connect.disabled = true;
    tell(said, "Connecting…");
    try {
      show(await invoke("home_connect", { address: address.value, token: token.value }));
    } catch (error) {
      tell(said, String(error), true);
    }
    connect.disabled = false;
  });
  // Enter connects, or does nothing, instead of saving the other tabs.
  for (const [field, act] of [
    [address, () => connect.click()],
    [token, () => connect.click()],
    [search, () => {}],
    [below, () => below.blur()],
  ]) {
    field.addEventListener("keydown", (event) => {
      if (event.key !== "Enter") return;
      event.preventDefault();
      act();
    });
  }
  search.addEventListener("input", filter);

  byId("home_forget").addEventListener("click", async () => {
    try {
      await invoke("home_forget");
      show(await invoke("home_page"));
      tell(said, "Disconnected. Delete the token in your Home Assistant profile too.");
    } catch (error) {
      tell(said, String(error), true);
    }
  });

  for (const control of [cold, below, doorbell, laundry]) {
    control.addEventListener("change", async () => {
      showBelow();
      const degrees = Number.parseFloat(below.value);
      const reacts = {
        cold: cold.value,
        cold_below: Number.isFinite(degrees) ? degrees : null,
        doorbell: doorbell.value,
        laundry: laundry.value,
      };
      try {
        await invoke("home_react", { reacts });
        tell(byId("home_react_said"), "Saved.");
      } catch (error) {
        tell(byId("home_react_said"), String(error), true);
      }
    });
  }

  // Home Assistant is asked only once the page is looked at.
  const panel = byId("tab_home");
  function seen() {
    if (panel.hidden || asked) return;
    asked = true;
    load();
  }
  new MutationObserver(seen).observe(panel, { attributes: true, attributeFilter: ["hidden"] });
  seen();
})();
