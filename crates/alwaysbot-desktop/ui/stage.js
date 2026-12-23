// The bot on the canvas's ledge. The canvas page sends the character (as
// Rust prepared it), the look and the mood; this page draws the character
// standing there. It has no access to the app, and a page of its own keeps
// the character's styles apart from the canvas's.

(() => {
  "use strict";

  const root = document.documentElement;
  const pet = document.getElementById("pet");
  const face = document.getElementById("face");
  const extra = document.getElementById("extra");
  const EXTRAS = { asleep: "z Z", thinking: "…", confused: "?" };

  let spec = null;
  let classes = "";
  let mood = "neutral";
  let talking = false;

  function draw() {
    if (!spec) return;
    const asleep = mood === "asleep";
    pet.className = `act-${asleep ? "sleep" : "stand"} right mood-${mood} ${classes}`.trim();
    face.className = `mood-${mood}${talking ? " talking" : ""}`;
    const state = asleep ? null : window.AlwaysBotCharacter.stateFor(mood, talking);
    window.AlwaysBotCharacter.showState(pet, face, spec, state);
    extra.textContent = EXTRAS[mood] ?? "";
  }

  // As large as the stage allows, feet on the ledge.
  function place() {
    if (!spec) return;
    const zoom = Math.min(
      (window.innerWidth - 12) / spec.width,
      (window.innerHeight - 14) / spec.height,
      1.4,
    );
    pet.style.setProperty("--pet-zoom", zoom.toFixed(3));
    const width = spec.width * zoom;
    const height = spec.height * zoom;
    pet.style.width = `${width}px`;
    pet.style.height = `${height}px`;
    const x = Math.round((window.innerWidth - width) / 2);
    const y = Math.round(window.innerHeight - height - 2);
    pet.style.transform = `translate(${x}px, ${y}px)`;
  }

  window.addEventListener("message", (event) => {
    // Only the canvas that holds this page may send it anything.
    if (event.source !== window.parent || window.parent === window) return;
    const sent = event.data ?? {};
    if (sent.theme === "light" || sent.theme === "dark") root.dataset.theme = sent.theme;
    if (typeof sent.still === "boolean") root.classList.toggle("still", sent.still);
    // Only a plain color reaches the style.
    if (typeof sent.glow === "string" && /^#[0-9a-f]{6}$/i.test(sent.glow)) {
      root.style.setProperty("--glow", sent.glow);
    }
    if (sent.spec) {
      spec = sent.spec;
      window.AlwaysBotCharacter.stop(pet);
      classes = window.AlwaysBotCharacter.build(pet, face, spec);
    }
    if (typeof sent.mood === "string" && /^[a-z]+$/.test(sent.mood)) mood = sent.mood;
    if (typeof sent.talking === "boolean") talking = sent.talking;
    draw();
    place();
  });
  window.addEventListener("resize", place);
  window.parent.postMessage({ ready: true }, "*");
})();
