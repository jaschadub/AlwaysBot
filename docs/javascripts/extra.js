// Back to top: show the button whenever the reader is a screen or more down
// the page, not only while scrolling up (the theme's default).
(function () {
  var tick = false;
  function update() {
    tick = false;
    document.body.classList.toggle("ab-top-shown", window.scrollY > window.innerHeight * 0.8);
  }
  window.addEventListener("scroll", function () {
    if (!tick) { tick = true; requestAnimationFrame(update); }
  }, { passive: true });
  document.addEventListener("DOMContentLoaded", update);
})();
