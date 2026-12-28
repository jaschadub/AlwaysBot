// Answer cards: a short answer drawn as a small card, such as the weather
// as a picture and a number. The engine checked the card; its text still
// comes from the model, so it is only ever set as text, never as markup,
// and the picture is picked from a fixed set by name.

(() => {
  "use strict";

  const PICTURES = {
    sun: "☀️",
    partly: "⛅",
    cloud: "☁️",
    rain: "🌧️",
    snow: "❄️",
    storm: "⛈️",
    fog: "🌫️",
    wind: "💨",
    note: "📝",
    star: "⭐",
    check: "✅",
    info: "ℹ️",
  };

  const SVG = "http://www.w3.org/2000/svg";

  // An empty drawing and a function that adds shapes to it.
  function drawing() {
    const svg = document.createElementNS(SVG, "svg");
    svg.setAttribute("viewBox", "0 0 26 26");
    const shape = (name, attributes) => {
      const node = document.createElementNS(SVG, name);
      for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value);
      svg.append(node);
      return node;
    };
    return [svg, shape];
  }

  // The one value all of `found` agree on, or null.
  function only(found) {
    return new Set(found).size === 1 ? found[0] : null;
  }

  const MONTH =
    "(?:Jan(?:uary)?|Feb(?:ruary)?|Mar(?:ch)?|Apr(?:il)?|May|June?|July?|Aug(?:ust)?" +
    "|Sept?(?:ember)?|Oct(?:ober)?|Nov(?:ember)?|Dec(?:ember)?)\\b\\.?";

  // The day of the month a card names, such as 28 for "Dec 28" or
  // "28 December", or null when it names none or more than one.
  function dayOn(card) {
    const text = `${card.big} | ${card.small ?? ""}`;
    const days = [
      // Not the start of a year or a time, nor a number that was cut off.
      ...text.matchAll(new RegExp(`\\b${MONTH} (\\d{1,2})(?![\\d:…])`, "g")),
      ...text.matchAll(new RegExp(`(?:^|[^\\d:.])(\\d{1,2})(?:st|nd|rd|th)? ${MONTH}`, "g")),
    ].map((match) => Number(match[1]));
    const day = only(days);
    return day >= 1 && day <= 31 ? day : null;
  }

  // The clock time a card names as minutes past midnight, or null when it
  // names none or more than one, or counts down ("9:30 left").
  function timeOn(card) {
    const countdown = /\b(?:left|remaining|to go|timer)\b/i.test(`${card.big} ${card.small ?? ""}`);
    const read = (text) =>
      only(
        [...text.matchAll(/(?:^|[^\d:.])(\d{1,2})(?::([0-5]\d))?(?![\d:…])(?:\s?([ap])\.?m\b)?/gi)]
          .filter(([, hour, minute, half]) => (half || (minute && !countdown)) && hour < 24)
          .map(([, hour, minute, half]) => {
            const base = half ? (hour % 12) + (half.toLowerCase() === "p" ? 12 : 0) : Number(hour);
            return base * 60 + Number(minute ?? 0);
          }),
      );
    // The large value is what the card is about; the line comes second.
    return read(card.big) ?? read(card.small ?? "");
  }

  // The calendar and clock emoji have a fixed day and time drawn on them by
  // the font (often July 17 and 3:00), which read as wrong ones beside the
  // right ones, so both are drawn here.

  // A calendar page with the card's own day, or with squares for the days
  // when it names none.
  function calendar(card) {
    const [svg, shape] = drawing();
    shape("rect", { x: 2, y: 4, width: 22, height: 20, rx: 3, fill: "#fff", stroke: "#8a909c" });
    shape("path", { d: "M2 10V7a3 3 0 0 1 3-3h16a3 3 0 0 1 3 3v3z", fill: "#d9433b" });
    for (const x of [8, 18]) {
      shape("path", { d: `M${x} 2v4`, stroke: "#545b69", "stroke-width": 2, "stroke-linecap": "round" });
    }
    const day = dayOn(card);
    if (day !== null) {
      shape("text", {
        x: 13,
        y: 21.2,
        "text-anchor": "middle",
        "font-size": 11.5,
        "font-weight": 800,
        fill: "#22262f",
      }).textContent = day;
      return svg;
    }
    for (const y of [12, 16, 20]) {
      for (const x of [5, 9.5, 14, 18.5]) {
        shape("rect", { x, y, width: 2.5, height: 2.5, rx: 0.5, fill: "#9aa1ae" });
      }
    }
    return svg;
  }

  // A clock whose hands show the card's own time, or a dial without hands
  // when it names none.
  function clock(card) {
    const [svg, shape] = drawing();
    shape("circle", { cx: 13, cy: 13, r: 11, fill: "#fff", stroke: "#545b69", "stroke-width": 2 });
    for (let hour = 0; hour < 12; hour += 1) {
      shape("path", {
        d: hour % 3 ? "M13 4.5v1" : "M13 4.5v2",
        stroke: "#8a909c",
        transform: `rotate(${hour * 30} 13 13)`,
      });
    }
    const time = timeOn(card);
    if (time !== null) {
      const hand = (d, width, color, turn) =>
        shape("path", {
          d,
          stroke: color,
          "stroke-width": width,
          "stroke-linecap": "round",
          transform: `rotate(${turn} 13 13)`,
        });
      hand("M13 13V8.5", 2.2, "#22262f", (time % 720) / 2);
      hand("M13 13V5.8", 1.5, "#d9433b", (time % 60) * 6);
    }
    shape("circle", { cx: 13, cy: 13, r: 1.3, fill: "#22262f" });
    return svg;
  }

  const DRAWN = { calendar, clock };

  // Fills `element` with the card: picture, value and line.
  function draw(element, card) {
    element.replaceChildren();
    element.classList.add("answer-card");
    element.classList.remove("ask-card");
    delete element.dataset.ask;
    element.dataset.icon = card.icon;
    const picture = document.createElement("span");
    picture.className = "card-picture";
    picture.setAttribute("aria-hidden", "true");
    if (Object.hasOwn(DRAWN, card.icon)) picture.append(DRAWN[card.icon](card));
    else picture.textContent = PICTURES[card.icon] ?? PICTURES.info;
    const big = document.createElement("strong");
    big.className = "card-big";
    big.textContent = card.big;
    // A word rather than a number gets smaller type.
    element.classList.toggle("long", [...card.big].length > 7);
    element.append(picture, big);
    if (card.small) {
      const small = document.createElement("span");
      small.className = "card-small";
      small.textContent = card.small;
      element.append(small);
    }
    element.setAttribute("aria-label", card.small ? `${card.big}, ${card.small}` : card.big);
    return element;
  }

  // The four answers to "may I use this tool?": once, always, no, never.
  // `answer(allow, always)` sends one. `offer` names the ones to show
  // ("once", "always", "no", "never"); all of them when it is missing.
  function answers(answer, offer) {
    const row = document.createElement("div");
    row.className = "answers";
    for (const [id, label, allow, always, kind] of [
      ["once", "Yes, once", true, false, "allow"],
      ["always", "Always", true, true, "allow always"],
      ["no", "No", false, false, "deny"],
      ["never", "Never", false, true, "deny always"],
    ]) {
      if (Array.isArray(offer) && !offer.includes(id)) continue;
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = label;
      button.className = kind;
      button.title = always
        ? `${label}: do not ask about this again (the settings can undo it)`
        : `${label}: just this time`;
      // The press must not reach the page: on the face it shows the
      // buttons under the head, which moves the card, and the release
      // then lands beside the button and opens the chat instead.
      button.addEventListener("pointerdown", (event) => event.stopPropagation());
      button.addEventListener("click", (event) => {
        event.stopPropagation();
        answer(allow, always);
      });
      row.append(button);
    }
    return row;
  }

  // The question card the bot holds up when a tool asks first: what it
  // wants to use and where that reaches, with the four answers. Reading
  // the clipboard or the screen brings its own question and line, and
  // fewer answers.
  function drawAsk(element, ask, answer) {
    element.replaceChildren();
    element.classList.add("answer-card", "ask-card");
    element.classList.remove("long");
    element.dataset.icon = "ask";
    element.dataset.ask = ask.id;
    const picture = document.createElement("span");
    picture.className = "card-picture";
    picture.setAttribute("aria-hidden", "true");
    picture.textContent = "🔑";
    const big = document.createElement("strong");
    big.className = "card-big";
    big.textContent = ask.title ?? `May I use ${ask.tool}?`;
    const small = document.createElement("span");
    small.className = "card-small";
    small.textContent = ask.line ?? `Reaches ${ask.to}`;
    small.title = small.textContent;
    element.append(picture, big, small);
    if (ask.details?.length) {
      // The whole call, so nothing is allowed from here unseen. Text only:
      // it holds what the model asked for.
      const details = document.createElement("div");
      details.className = "card-details";
      details.tabIndex = 0;
      details.setAttribute("role", "group");
      details.setAttribute("aria-label", "What it sends");
      for (const line of ask.details) {
        const row = document.createElement("div");
        row.textContent = line;
        details.append(row);
      }
      element.append(details);
    }
    element.append(answers(answer, ask.offer));
    element.setAttribute("aria-label", `${big.textContent} ${small.textContent}.`);
    return element;
  }

  // A new card element.
  function build(card) {
    return draw(document.createElement("div"), card);
  }

  window.AlwaysBotCard = { draw, build, drawAsk, answers };
})();
