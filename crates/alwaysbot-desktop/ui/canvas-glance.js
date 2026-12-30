// The small form of a card, and the pictures of cards to pick from, which
// are the same small forms with sample contents.
//
// window.AlwaysBotGlance:
//   draw(node, glance, press)  draws what Rust says a card comes to
//   tile(offer, run)           a picture to pick, as a button
//   STARTERS, offered(offers)  what there is to pick

(() => {
  "use strict";

  const { el, svg, sky } = window.AlwaysBotParts;

  function line(values) {
    const picture = svg("svg", {
      class: "spark", viewBox: "0 0 100 30", preserveAspectRatio: "none", "aria-hidden": "true",
    });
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

  // "4:05", "2 h 10 min", "3 days"
  function left(until) {
    const seconds = Math.max(0, Math.round(until - Date.now() / 1000));
    if (seconds < 3600) return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
    const hours = Math.floor(seconds / 3600);
    if (hours < 24) return `${hours} h ${Math.floor((seconds % 3600) / 60)} min`;
    const days = Math.floor(hours / 24);
    return days === 1 ? "1 day" : `${days} days`;
  }

  function draw(node, glance, press = null) {
    const { big = "", small = "", change = null, tone = "neutral" } = glance;
    const words = el("div", "words");
    const top = el("p", "big", big);
    // Long words get the size of words, not of a number.
    if (big.length > 12) top.classList.add("long");
    if (glance.until) {
      const tick = () => (top.textContent = left(glance.until));
      tick();
      const every = setInterval(() => (node.contains(top) ? tick() : clearInterval(every)), 1000);
    }
    if (change !== null) {
      const way = change < 0 ? "▼" : "▲";
      const by = el("span", `by ${change < 0 ? "down" : "up"}`, `${way} ${Math.abs(change).toFixed(1)}%`);
      top.append(" ", by);
    }
    if (top.textContent) words.append(top);
    if (small) words.append(el("p", "less", small));
    const all = [];
    if (glance.sky) all.push(sky(glance.sky[0].toLowerCase(), glance.sky[1]));
    all.push(words);
    if (glance.line?.length > 2 && !glance.press) all.push(line(glance.line));
    if (glance.press && press) {
      const button = el("button", "press", glance.press.label);
      button.type = "button";
      button.addEventListener("click", () => press(glance.press, button));
      all.push(button);
    } else if (glance.press) all.push(el("span", "press", glance.press.label));
    node.dataset.tone = tone;
    node.replaceChildren(...all);
  }

  function tile(offer, run) {
    const button = el("button", "tile");
    button.type = "button";
    button.append(el("span", "name", offer.name));
    const glance = el("span", "glance");
    draw(glance, offer.like ?? { small: "" });
    // What the picture shows is only an example.
    glance.setAttribute("aria-hidden", "true");
    button.append(glance);
    button.addEventListener("click", () => run(offer.deed));
    return button;
  }

  const live = (feed) => ({ do: "live", feed });
  const topics = (...all) => ({ do: "show", topics: all });
  const ready = (name) => ({ do: "item", name, kept: false });
  const press = (label) => ({ label });
  const UP = [3, 4, 3.6, 5, 4.7, 6, 5.6, 7, 6.8, 8];

  const DAY = { name: "My day", also: "calendar agenda meetings", like: { big: "10:30", small: "Coffee with Sam" }, deed: topics("day") };
  const LIST = { name: "A list", also: "to-do todo checklist tasks", like: { big: "3 to do", small: "Milk, bread, stamps" }, deed: { do: "list" } };
  const NOTE = { name: "A note", also: "notes write", like: { small: "Ideas for the garden…" }, deed: { do: "notes" } };
  const TIMER = { name: "Timer", also: "focus countdown pomodoro", like: { big: "25:00", small: "Focus", press: press("Start") }, deed: live({ kind: "timer" }) };
  const COMPUTER = { name: "This computer", also: "cpu memory load system", like: { big: "CPU 12%", small: "Memory 41%", line: [2, 5, 3, 6, 4, 4, 7, 3] }, deed: topics("computer") };
  const PRICES = { name: "Crypto watchlist", also: "bitcoin ethereum prices coins money", like: { big: "Bitcoin", change: 2.1, small: "and 3 more", line: UP }, deed: ready("Crypto watchlist") };
  const weather = (place) => ({
    name: "Weather", also: "forecast rain sun temperature",
    like: { big: "18°", small: "Partly cloudy", sky: ["partly", false] },
    deed: place ? live({ kind: "weather" }) : { begin: "weather in " },
  });

  const STARTERS = [weather(false), PRICES, DAY, TIMER, LIST, COMPUTER];

  function offered(offers) {
    const known = new Set([PRICES.name]);
    const cards = [
      weather(offers.place), PRICES, DAY, TIMER, LIST, NOTE,
      ...(offers.music ? [{ name: "Music", also: "song player spotify playing", like: { big: "A song", small: "Its artist", press: press("Pause") }, deed: live({ kind: "music" }) }] : []),
      { name: "Reminders", also: "alarms", like: { big: "4:00", small: "Call the dentist" }, deed: topics("reminders") },
      { name: "News", also: "headlines", like: { big: "A headline", small: "2 hours ago" }, deed: live({ kind: "news" }) },
      { name: "World clock", also: "time zones cities", like: { big: "9:41", small: "Tokyo" }, deed: live({ kind: "clock" }) },
      { name: "Water log", also: "track habit glasses drink", like: { big: "3 of 8", small: "glasses today", press: press("A glass") }, deed: { begin: "log my water" } },
      { name: "Kanban board", also: "tasks columns cards project", like: { big: "5 cards", small: "2 To do, 1 Doing, 2 Done" }, deed: { begin: "a kanban board" } },
    ];
    const machine = [
      COMPUTER,
      { name: "Controls", also: "volume bluetooth microphone sound", like: { big: "Volume 40%" }, deed: live({ kind: "controls" }) },
      { name: "Copies and downloads", also: "clipboard files", like: { big: "photo.jpg", small: "2 minutes ago" }, deed: live({ kind: "clips" }) },
      ...(offers.home ? [{ name: "Home", also: "lights house", like: { big: "2 on", small: "of 6 switches" }, deed: live({ kind: "home" }) }] : []),
      { name: "Status lights", also: "server site check ping monitor", like: { big: "All 3 fine", tone: "positive" }, deed: { begin: "status lights for " } },
      ...(offers.agents ? [{ name: "Agents", also: "coding sessions", like: { big: "2 working" }, deed: live({ kind: "agents" }) }] : []),
      { name: "Builds…", also: "github ci checks", like: { big: "main", small: "passed", tone: "positive" }, deed: { begin: "builds from " } },
      { name: "GitHub issues…", also: "bugs repository", like: { big: "14 rows", small: "The newest issue" }, deed: { begin: "issues from " } },
      offers.journal
        ? { name: "This computer's log", also: "journal events errors", like: { big: "200 events", small: "The newest one" }, deed: live({ kind: "log" }) }
        : { name: "A log file…", also: "events errors", like: { big: "200 events", small: "The newest one" }, deed: { begin: "show the log ~/" } },
      { name: "Watches", also: "alerts", like: { big: "2 watches" }, deed: topics("watches") },
      { name: "What I did", also: "activity log", like: { small: "Everything the bot did today" }, deed: topics("activity") },
    ];
    const own = [
      ...(offers.items ?? []).map((name) => ({ name, like: { small: "Yours" }, deed: { do: "item", name, kept: true } })),
      { name: "Design a card…", also: "make new item", like: { small: "Say what it should show" }, deed: { begin: "make me a card with " } },
      { name: "From a file…", also: "import item", like: { small: "One somebody gave you" }, deed: { file: true } },
    ];
    const samples = (offers.ready ?? [])
      .filter((name) => !known.has(name))
      .map((name) => ({ name, also: "sample", like: { small: "Ready to change" }, deed: ready(name) }));
    const tools = (offers.tools ?? []).map((tool) => ({ name: tool.label, also: "tool", like: { small: "From your tools" }, deed: live(tool.feed) }));
    return [["", cards], ["This computer and your work", machine], ["Your own", own], ["From your tools", tools], ["To start from", samples]];
  }

  window.AlwaysBotGlance = { draw, tile, STARTERS, offered };
})();
