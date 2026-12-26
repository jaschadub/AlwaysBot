// The settings window's character preview. The settings page sends the
// pack (as Rust prepared it) and the desktop's look; this page shows the pet
// going through a few of its moves. It has no access to the app.

(() => {
  "use strict";

  const pet = document.getElementById("pet");
  const face = document.getElementById("face");
  const extra = document.getElementById("extra");

  window.AlwaysBotCharacter.live(pet, ["breath", "ear", "tail"]);
  window.AlwaysBotCharacter.live(face, ["blink", "breath"]);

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

  // The pack's looks for listening, speaking and working, if it has them:
  // the mood (and talking) that brings each on.
  const STATES = [
    ["listening", "listening", false],
    ["speaking", "happy", true],
    ["working", "thinking", false],
  ];

  // The usual turns, then the pack's state looks, then each of its own
  // moves.
  function turns() {
    const looks = spec?.states?.looks ?? {};
    const states = STATES.filter(([name]) => looks[name]).map(([, mood, talking]) => [
      "stand",
      mood,
      talking ? "talking" : null,
      3000,
    ]);
    const own = (spec?.moves ?? []).map((m) => ["perform", "excited", m, m.seconds * 1000 + 600]);
    // Scenes with props: idle ones like moves, the sleep scene in and out.
    const scenes = (spec?.props?.scenes ?? []).flatMap((s) =>
      s.when === "sleep"
        ? [
            ["sleep", "asleep", s, (s.seconds + 3) * 1000],
            ["stand", "neutral", null, s.wake_seconds * 1000 + 800],
          ]
        : [["perform", "excited", s, s.seconds * 1000 + 600]],
    );
    return [...SHOW, ...states, ...own, ...scenes];
  }

  function show() {
    const all = turns();
    const [act, mood, picked, lasts] = all[step % all.length];
    step += 1;
    const own = typeof picked === "object" && picked !== null;
    const talking = picked === "talking";
    const trick = own ? (picked.when === "sleep" ? null : "move") : talking ? null : picked;
    window.AlwaysBotCharacter.stop(pet);
    const tricks = trick ? ` trick-${trick}` : "";
    pet.className = `act-${act} right mood-${mood}${tricks} ${packClasses}`.trim();
    face.className = `mood-${mood}${talking ? " talking" : ""}`;
    const state = act === "sleep" ? null : window.AlwaysBotCharacter.stateFor(mood, talking);
    window.AlwaysBotCharacter.showState(pet, face, spec, state);
    extra.textContent = EXTRAS[mood] ?? "";
    window.AlwaysBotCharacter.sleepScene(pet, spec, own && picked.when === "sleep", false);
    if (own && picked.when !== "sleep") window.AlwaysBotCharacter.play(pet, spec, picked.name, false);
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
    // Only a plain color reaches the style.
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
