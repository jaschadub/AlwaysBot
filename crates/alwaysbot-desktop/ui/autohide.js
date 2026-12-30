// Puts the pet's chat away once nothing has happened in it for the minutes
// the user chose in Settings (0: never).

"use strict";

// `area` is the chat: the pointer, the wheel and keys in it count as use.
// `isOpen` says whether it is open and `isNeeded` whether it must stay for
// now (a reply under way, a question, unsent text). The last one closes it.
window.attachAutoHide = ({ area, isOpen, isNeeded, hide }) => {
  let wait = 0;
  let last = 0;
  let timer = null;

  // Something happened: the minutes start over. Only the time is noted, as
  // this runs for every move of the pointer; the timer looks at it later.
  function touch() {
    last = performance.now();
    if (timer === null && wait > 0 && isOpen()) timer = setTimeout(look, wait);
  }

  function look() {
    timer = null;
    if (wait <= 0 || !isOpen()) return;
    if (isNeeded()) {
      touch();
      return;
    }
    const left = last + wait - performance.now();
    if (left > 0) timer = setTimeout(look, left);
    else hide();
  }

  // A pointer that lies still is not use, even when the page changes
  // under it and the browser reports a move for that.
  let at = "";
  area.addEventListener("pointermove", (event) => {
    const now = `${event.screenX},${event.screenY}`;
    if (now === at) return;
    at = now;
    touch();
  });
  for (const kind of ["pointerdown", "wheel", "keydown", "input"]) {
    area.addEventListener(kind, touch, { passive: true });
  }

  return {
    touch,
    set(minutes) {
      wait = Math.max(0, Number(minutes) || 0) * 60_000;
      clearTimeout(timer);
      timer = null;
      touch();
    },
  };
};
