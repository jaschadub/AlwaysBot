// A countdown for running timers: a small chip beside the bot with the
// time left on the soonest one ("4:32"), and how many more run. The engine
// sends the list whenever it changes; the page only counts down. Text is
// set only as text.
(() => {
  function left(seconds) {
    const s = Math.max(0, Math.round(seconds));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const rest = String(s % 60).padStart(2, "0");
    return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${rest}` : `${m}:${rest}`;
  }

  // Puts the chip into `host`. Returns `set(timers)`, where each timer has
  // `due` (seconds since 1970) and `text`.
  function attach(host) {
    const chip = document.createElement("div");
    chip.className = "timer-chip";
    chip.hidden = true;
    chip.setAttribute("role", "timer");
    const time = document.createElement("span");
    time.className = "time";
    const more = document.createElement("span");
    more.className = "more";
    chip.append(time, more);
    host.append(chip);
    let timers = [];
    let ticking = null;

    function draw() {
      const now = Date.now() / 1000;
      timers = timers.filter((t) => t.due > now - 1);
      if (timers.length === 0) {
        chip.hidden = true;
        clearInterval(ticking);
        ticking = null;
        return;
      }
      const next = timers[0];
      time.textContent = left(next.due - now);
      more.textContent = timers.length > 1 ? ` +${timers.length - 1}` : "";
      chip.title = timers.map((t) => `${t.text}: ${left(t.due - now)}`).join("\n");
      chip.hidden = false;
    }

    function set(list) {
      timers = [...list].sort((a, b) => a.due - b.due);
      draw();
      if (timers.length > 0 && ticking === null) ticking = setInterval(draw, 1000);
    }

    return { set };
  }

  window.AlwaysBotTimer = { attach, left };
})();
