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
    calendar: "📅",
    note: "📝",
    star: "⭐",
    check: "✅",
    info: "ℹ️",
  };

  // Fills `element` with the card: picture, value and line.
  function draw(element, card) {
    element.replaceChildren();
    element.classList.add("answer-card");
    element.dataset.icon = card.icon;
    const picture = document.createElement("span");
    picture.className = "card-picture";
    picture.setAttribute("aria-hidden", "true");
    picture.textContent = PICTURES[card.icon] ?? PICTURES.info;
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

  // A new card element.
  function build(card) {
    return draw(document.createElement("div"), card);
  }

  window.AlwaysBotCard = { draw, build };
})();
