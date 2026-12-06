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
  let size = null;
  let step = 0;
  let timer = null;

  function show() {
    const [act, mood, trick, lasts] = SHOW[step % SHOW.length];
    step += 1;
    const tricks = trick ? ` trick-${trick}` : "";
    pet.className = `act-${act} right mood-${mood}${tricks} ${packClasses}`.trim();
    face.className = `mood-${mood}`;
    extra.textContent = EXTRAS[mood] ?? "";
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
    const { spec, theme } = event.data ?? {};
    if (theme) document.documentElement.dataset.theme = theme;
    if (!spec) return;
    packClasses = window.AlwaysBotCharacter.build(pet, face, spec);
    size = { width: spec.width, height: spec.height };
    place();
    clearTimeout(timer);
    step = 0;
    show();
  });
  window.addEventListener("resize", place);
  window.parent.postMessage({ ready: true }, "*");
})();
