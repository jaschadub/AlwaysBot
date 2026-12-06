// Light or dark, as the desktop is set. Rust reads the desktop's choice and
// says when it changes; the style sheets do the rest.

(() => {
  "use strict";

  const set = (theme) => {
    document.documentElement.dataset.theme = theme;
  };
  window.__TAURI__.core
    .invoke("current_theme")
    .then(set)
    .catch((error) => console.error("current_theme", error));
  window.__TAURI__.event.listen("theme", (event) => set(event.payload));
})();
