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

  function about(next) {
    sheet = next;
    chip.hidden = !next;
    title.textContent = next ? `About ${next.title}` : "";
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
    const { id } = sheet;
    about(null);
    invoke("canvas_ask", { id, text }).catch((error) => {
      trouble(String(error));
      if (!input.value) input.value = text;
    });
  };
};
