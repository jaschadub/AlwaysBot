// When each chat line was written: the time under the line, and the date on
// a line of its own above the first one of each day. The time is kept both
// ways, 12-hour and 24-hour; the style sheet shows the one the user's time
// format asks for (data-clock, set by theme.js), so a change of the setting
// also changes the lines already there.

(() => {
  "use strict";

  const two = (n) => String(n).padStart(2, "0");

  // As hours.rs writes them: "3:40 PM" and "15:40".
  const twelve = (at) => `${at.getHours() % 12 || 12}:${two(at.getMinutes())} ${at.getHours() < 12 ? "AM" : "PM"}`;
  const twentyFour = (at) => `${two(at.getHours())}:${two(at.getMinutes())}`;

  const dayKey = (at) => `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}`;
  const dayName = (at) =>
    at.toLocaleDateString("en-US", { weekday: "long", month: "long", day: "numeric", year: "numeric" });

  const isDay = (item) => Boolean(item?.classList.contains("day"));

  // Adds `item` to the end of the chat, marked with when it was written.
  function append(log, item, at = new Date()) {
    const key = dayKey(at);
    if ([...log.querySelectorAll(":scope > .day")].at(-1)?.dataset.day !== key) {
      const day = document.createElement("li");
      day.className = "day";
      day.dataset.day = key;
      day.textContent = dayName(at);
      log.append(day);
    }
    // Who answered belongs to the reply above it, which has its time.
    if (!item.classList.contains("origin")) {
      item.dataset.time12 = twelve(at);
      item.dataset.time24 = twentyFour(at);
    }
    log.append(item);
  }

  // Drops the oldest lines past `keep`. The date above the oldest line left
  // stays; a date with no lines left goes.
  function trim(log, keep) {
    while (log.children.length > keep) {
      const first = log.firstElementChild;
      if (isDay(first) && !isDay(first.nextElementSibling)) first.nextElementSibling.remove();
      else first.remove();
    }
    while (isDay(log.firstElementChild) && isDay(log.children[1])) log.firstElementChild.remove();
  }

  window.AlwaysBotStamp = { append, trim };
})();
