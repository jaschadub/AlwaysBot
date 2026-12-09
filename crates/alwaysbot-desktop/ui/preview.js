// The settings window's character preview. The settings page sends the
// pack (as Rust prepared it) and the desktop's look; this page shows the pet
// going through a few of its moves. It has no access to the app.

(() => {
  "use strict";

  const pet = document.getElementById("pet");
  const face = document.getElementById("face");
  const extra = document.getElementById("extra");

  // What the preview shows in turn: the pet's act, mood and trick.
  const SHOW = [
    ["stand", "neutral", null, 2500],
    ["walk", "neutral", null, 3000],
    ["stand", "happy", null, 2000],
    ["perform", "excited", "dance", 4000],
    ["sleep", "asleep", null, 3000],
  ];
  const EXTRAS = { asleep: "z Z" };

  let packClasses = "";
  let spec = null;
  let size = null;
  let step = 0;
  let timer = null;

  // The usual turns, then each of the pack's own moves.
  function turns() {
    const own = (spec?.moves ?? []).map((m) => ["perform", "excited", m, m.seconds * 1000 + 600]);
    return [...SHOW, ...own];
  }

  function show() {
    const all = turns();
    const [act, mood, picked, lasts] = all[step % all.length];
    step += 1;
    const own = typeof picked === "object" && picked !== null;
    const trick = own ? "move" : picked;
    window.AlwaysBotCharacter.stop(pet);
    const tricks = trick ? ` trick-${trick}` : "";
    pet.className = `act-${act} right mood-${mood}${tricks} ${packClasses}`.trim();
    face.className = `mood-${mood}`;
    extra.textContent = EXTRAS[mood] ?? "";
    if (own) window.AlwaysBotCharacter.play(pet, spec, picked.name, false);
    timer = setTimeout(show, lasts);
  }

  function place() {
    if (!size) return;
    const x = (window.innerWidth - size.width) / 2;
    const y = window.innerHeight - size.height - 6;
    pet.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
  }

  window.addEventListener("message", (event) => {
    // Only the settings page that holds this one may send it a pack.
    if (event.source !== window.parent || window.parent === window) return;
    const { spec: sent, theme, glow } = event.data ?? {};
    if (theme === "light" || theme === "dark") document.documentElement.dataset.theme = theme;
    // Only a plain colour reaches the style.
    if (typeof glow === "string" && /^#[0-9a-f]{6}$/i.test(glow)) {
      document.documentElement.style.setProperty("--glow", glow);
    }
    if (!sent) return;
    spec = sent;
    packClasses = window.AlwaysBotCharacter.build(pet, face, spec);
    size = { width: spec.width, height: spec.height };
    pet.style.setProperty("--stride", `${(0.5 / (spec.traits?.walk_speed ?? 1)).toFixed(3)}s`);
    place();
    clearTimeout(timer);
    step = 0;
    show();
  });
  window.addEventListener("resize", place);
  window.parent.postMessage({ ready: true }, "*");
})();
