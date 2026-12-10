// Envelopes the bot carries until they are opened: a reminder that came
// due, or a reply that finished while the user was away. One soft tap when
// one arrives (none when quiet), a label on hover, and a click opens it.
// Everything is drawn from DOM nodes; text is set only as text.
(() => {
  const SVG = "http://www.w3.org/2000/svg";

  function svg(name, attributes) {
    const node = document.createElementNS(SVG, name);
    for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value);
    return node;
  }

  function picture() {
    const drawing = svg("svg", { viewBox: "0 0 32 22", "aria-hidden": "true", class: "paper" });
    drawing.append(
      svg("rect", { x: 1, y: 1, width: 30, height: 20, rx: 3, class: "body" }),
      svg("path", { d: "M2 3 L16 13 L30 3", class: "flap" }),
    );
    return drawing;
  }

  // A soft double tap, like a knuckle on glass. Quiet and short; skipped
  // when the page may not play sound yet.
  let sound = null;
  function tap() {
    try {
      sound = sound ?? new AudioContext();
      const now = sound.currentTime;
      for (const [at, pitch] of [
        [0, 1250],
        [0.13, 1050],
      ]) {
        const tone = sound.createOscillator();
        const level = sound.createGain();
        tone.type = "sine";
        tone.frequency.value = pitch;
        level.gain.setValueAtTime(0.0001, now + at);
        level.gain.exponentialRampToValueAtTime(0.07, now + at + 0.006);
        level.gain.exponentialRampToValueAtTime(0.0001, now + at + 0.09);
        tone.connect(level).connect(sound.destination);
        tone.start(now + at);
        tone.stop(now + at + 0.1);
      }
    } catch {
      // No sound is fine; the envelope still shows.
    }
  }

  // Puts the envelope holder into `host`. `open(id)` is called when one is
  // clicked. Returns what the page needs to add and take envelopes.
  function attach(host, open) {
    const held = [];
    const button = document.createElement("button");
    button.type = "button";
    button.className = "envelope";
    button.hidden = true;
    const count = document.createElement("span");
    count.className = "count";
    const tag = document.createElement("span");
    tag.className = "tag";
    const label = document.createElement("strong");
    const small = document.createElement("small");
    tag.append(label, small);
    button.append(picture(), count, tag);
    host.append(button);

    // Opened by click; the pet's own mouse handling calls `open` for a
    // press on it, so stop the click reaching the window behind.
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      if (held.length) open(held[0].id);
    });
    button.addEventListener("mousedown", (event) => event.stopPropagation());

    function draw() {
      const first = held[0];
      button.hidden = !first;
      if (!first) return;
      label.textContent = first.label;
      small.textContent = first.small;
      button.dataset.id = first.id;
      button.dataset.what = first.what;
      count.textContent = held.length > 1 ? String(held.length) : "";
      count.hidden = held.length < 2;
      button.title = `${first.label}, ${first.small}. Click to open`;
      button.setAttribute("aria-label", button.title);
    }

    return {
      add(event) {
        const known = held.findIndex((e) => e.id === event.id);
        // Carried already: only knocks again when brought to a user who
        // is back (the morning brief).
        if (known >= 0 && !event.bring) return;
        if (known >= 0) held[known] = event;
        else held.push(event);
        draw();
        // The knock: the envelope wiggles, and taps once unless quiet.
        button.classList.remove("knock");
        void button.offsetWidth;
        button.classList.add("knock");
        if (!event.quiet) tap();
      },
      remove(id) {
        const at = held.findIndex((e) => e.id === id);
        if (at >= 0) held.splice(at, 1);
        draw();
      },
      // The reply envelope, if one is carried: opening the chat by hand
      // makes it moot.
      reply() {
        return held.find((e) => e.what === "reply")?.id ?? null;
      },
      get any() {
        return held.length > 0;
      },
      button,
    };
  }

  window.AlwaysBotEnvelope = { attach };
})();
