// What the canvas hands to the chat: words typed there that were meant for
// the bot, or a sheet to ask about. The words wait in the message box; the
// sheet is named above it and goes along with the next message.

"use strict";

window.attachAbout = ({ input, form, invoke, listen, trouble }) => {
  let sheet = null;

  const chip = document.createElement("p");
  chip.id = "about";
  chip.hidden = true;
  const title = document.createElement("span");
  const off = document.createElement("button");
  off.type = "button";
  off.title = "Not about this sheet";
  off.setAttribute("aria-label", off.title);
  off.textContent = "✕";
  chip.append(title, off);
  form.before(chip);

  // One event of a log is shown whole: it is all that goes along.
  const event = document.createElement("q");
  const goes = document.createElement("small");
  chip.append(event, goes);

  function about(next) {
    sheet = next;
    chip.hidden = !next;
    chip.classList.toggle("event", Boolean(next?.event));
    title.textContent = next ? `About ${next.event ? "this event in " : ""}${next.title}` : "";
    event.hidden = !next?.event;
    event.textContent = next?.event ?? "";
    event.scrollTop = 0;
    goes.hidden = !next?.event;
    goes.textContent = !next?.event
      ? ""
      : next.to
        ? `Sending takes this event, and nothing else of the log, to ${next.to}.`
        : "Only this event goes to the brain on this computer.";
  }
  off.addEventListener("click", () => {
    about(null);
    input.focus();
  });

  listen("chat-fill", ({ payload }) => {
    about(payload.about ?? null);
    if (payload.text) {
      // What was being written stays.
      const draft = input.value.trimEnd();
      input.value = draft ? `${draft}\n${payload.text}` : payload.text;
      input.dispatchEvent(new Event("input"));
    }
    input.focus();
  });

  // Sends a message, with the sheet it is about if there is one.
  return (text) => {
    // A chat command is not about anything.
    if (!sheet || text.startsWith("/")) {
      invoke("send", { text }).catch((error) => console.error("send", error));
      return;
    }
    const asked = sheet;
    about(null);
    invoke("canvas_ask", { id: asked.id, text, event: asked.event ?? null }).catch((error) => {
      trouble(String(error));
      if (!input.value) input.value = text;
    });
  };
};
