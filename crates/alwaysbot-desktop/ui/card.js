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
    clock: "🕒",
    note: "📝",
    star: "⭐",
    check: "✅",
    info: "ℹ️",
  };

  const SVG = "http://www.w3.org/2000/svg";

  // A calendar page with squares for the days. The calendar emoji has a
  // fixed day drawn on it by the font (often July 17), which reads as a
  // wrong date beside the right one, so the page is drawn here and names
  // no day.
  function calendar() {
    const svg = document.createElementNS(SVG, "svg");
    svg.setAttribute("viewBox", "0 0 26 26");
    const shape = (name, attributes) => {
      const node = document.createElementNS(SVG, name);
      for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value);
      svg.append(node);
    };
    shape("rect", { x: 2, y: 4, width: 22, height: 20, rx: 3, fill: "#fff", stroke: "#8a909c" });
    shape("path", { d: "M2 10V7a3 3 0 0 1 3-3h16a3 3 0 0 1 3 3v3z", fill: "#d9433b" });
    for (const x of [8, 18]) {
      shape("path", { d: `M${x} 2v4`, stroke: "#545b69", "stroke-width": 2, "stroke-linecap": "round" });
    }
    for (const y of [12, 16, 20]) {
      for (const x of [5, 9.5, 14, 18.5]) {
        shape("rect", { x, y, width: 2.5, height: 2.5, rx: 0.5, fill: "#9aa1ae" });
      }
    }
    return svg;
  }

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
    if (card.icon === "calendar") picture.append(calendar());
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
