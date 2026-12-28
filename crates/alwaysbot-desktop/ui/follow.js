// Keeps a chat log at its newest line. The log follows new text until the
// user scrolls up to read something older, and picks up again once they are
// back at the bottom. It also holds the bottom while the log is hidden or
// changes size: a hidden element has no height to scroll, so a scroll set
// while the chat was closed is lost, and opening the chat (or the window
// growing around it) would otherwise show the oldest lines.

(() => {
  "use strict";

  // How close to the bottom, in pixels, still counts as at the bottom.
  const SLACK = 24;

  function follow(log) {
    let following = true;

    const atBottom = () => log.scrollHeight - log.scrollTop - log.clientHeight <= SLACK;

    function toBottom() {
      log.scrollTop = log.scrollHeight;
    }

    log.addEventListener("scroll", () => {
      // A hidden log reports no height; that says nothing about the user.
      if (log.clientHeight === 0) return;
      following = atBottom();
    });

    // Shown, hidden or resized: put it back where it was following.
    new ResizeObserver(() => {
      if (following) toBottom();
    }).observe(log);

    // A picture in the log got its height (picture.js).
    window.addEventListener("picture-drawn", () => {
      if (following) toBottom();
    });

    return {
      // New text arrived: scroll only if the user has not scrolled away.
      update() {
        if (following) toBottom();
      },
      // The user sent something or opened the chat: go to the newest line.
      jump() {
        following = true;
        toBottom();
        // Once more after layout, for a chat that is only now being shown.
        requestAnimationFrame(() => {
          if (following) toBottom();
        });
      },
    };
  }

  window.AlwaysBotFollow = { follow };
})();
