// Light or dark, the accent's colors, the Info Sheet's style and whether
// times are written on the 12-hour or 24-hour clock. Rust works
// them out (the desktop's theme, the user's choices, the character's own,
// tints that stay readable) and says when they change; this sets
// data-theme, data-sheet, data-clock and the color variables, and the style sheets do
// the rest. The settings window also calls
// window.alwaysbotLook(look) to show a choice before it is saved.

(() => {
  "use strict";

  const root = document.documentElement;

  // The one fixed-width font list, --mono. On Linux it is only the
  // desktop's own monospace font: where someone's fontconfig prefers a sans
  // font, naming a font that is not installed gets that sans font, and the
  // rest of the list is never tried. The name is there twice because the
  // web view shrinks the text when it stands alone.
  const mac = /Mac/.test(navigator.userAgent);
  root.style.setProperty("--mono", `${mac ? '"SF Mono", Menlo' : "monospace"}, monospace`);

  const apply = (look) => {
    if (!look) return;
    root.dataset.theme = look.theme;
    if (look.sheet) root.dataset.sheet = look.sheet;
    if (look.clock) root.dataset.clock = look.clock;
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
