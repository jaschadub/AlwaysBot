// The message box grows to more lines as the text wraps or gains line
// breaks, up to a few lines (then it scrolls), and goes back to one line
// once the message is sent. Enter sends; Shift+Enter starts a new line.
//
// The box takes its room from the chat log above it, never from the screen:
// the window does not grow. Pages whose log has a fixed largest height read
// the box's extra height from the --input-extra variable on the form's parent.
//
// Attach after the "/" command list (slash.js), so that the list sees Enter
// first and can fill a partly typed command in instead of sending it.

"use strict";

window.attachGrowingInput = ({ input, form }) => {
  // Lines the box shows before it scrolls.
  const MOST_LINES = 6;

  let oneLine = 0;

  function fit() {
    const style = getComputedStyle(input);
    const line = parseFloat(style.lineHeight) || 20;
    const edges =
      parseFloat(style.paddingTop) +
      parseFloat(style.paddingBottom) +
      parseFloat(style.borderTopWidth) +
      parseFloat(style.borderBottomWidth);
    oneLine = line + edges;
    const most = line * MOST_LINES + edges;
    input.style.height = "auto";
    // scrollHeight leaves out the border; an empty box is one line.
    const borders = parseFloat(style.borderTopWidth) + parseFloat(style.borderBottomWidth);
    const wanted = Math.max(oneLine, input.scrollHeight + borders);
    const height = Math.min(wanted, most);
    input.style.height = `${height}px`;
    input.style.overflowY = wanted > most ? "auto" : "hidden";
    // On the chat around the form, so the log beside it can read them.
    const chat = form.parentElement;
    chat.style.setProperty("--input-extra", `${Math.max(0, height - oneLine)}px`);
    chat.style.setProperty("--input-line", `${oneLine}px`);
  }

  input.addEventListener("input", fit);

  input.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || event.defaultPrevented || event.isComposing) return;
    if (event.shiftKey) return; // a new line, typed as usual
    event.preventDefault();
    form.requestSubmit();
  });

  // The page empties the box when it sends; fit it once that is done.
  form.addEventListener("submit", () => setTimeout(fit));

  // A width change rewraps the text (the window or the font size changed).
  let width = 0;
  new ResizeObserver(() => {
    if (input.clientWidth !== width) {
      width = input.clientWidth;
      fit();
    }
  }).observe(input);

  fit();
  return { fit };
};
