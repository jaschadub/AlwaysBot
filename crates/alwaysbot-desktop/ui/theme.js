// Light or dark, and the accent's colours. Rust works out both (the
// desktop's theme, the user's choices, tints that stay readable) and says
// when they change; this sets data-theme and the colour variables, and the
// style sheets do the rest. The settings window also calls
// window.alwaysbotLook(look) to show a choice before it is saved.

(() => {
  "use strict";

  const root = document.documentElement;

  const apply = (look) => {
    if (!look) return;
    root.dataset.theme = look.theme;
    const tints = look.palette?.[look.theme];
    if (!tints) return;
    root.style.setProperty("--accent", tints.accent);
    root.style.setProperty("--on-accent", tints.on_accent);
    root.style.setProperty("--you", tints.you);
    root.style.setProperty("--glow", tints.glow);
  };
  window.alwaysbotLook = apply;

  window.__TAURI__.core
    .invoke("current_look")
    .then(apply)
    .catch((error) => console.error("current_look", error));
  window.__TAURI__.event.listen("look", (event) => {
    // While the settings window shows a choice that is not saved, the
    // saved look does not undo it.
    if (window.alwaysbotPreviewing) return;
    apply(event.payload);
  });
})();
