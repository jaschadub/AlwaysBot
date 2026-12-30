// A question from a coding agent (agent_calls.rs): the bot holds it up on
// a card and the chat keeps it on a line, both with the same buttons: the
// choices the agent offers, a way to answer in the user's own words, and a
// way to put it away. Everything the agent wrote is set as text, never as
// markup.
//
// What is typed in the message box answers the agent only after "Type an
// answer" was pressed; the box then says whom it answers.
(() => {
  "use strict";

  const PLACEHOLDER = "Say something";

  // `card` is the element cards are drawn in; `hold` shows it once drawn
  // and `write` opens the chat with the message box ready.
  function attach({ card, input, addLine, hold, write, call }) {
    let open = null;
    let line = null;
    let replying = false;

    function send(text) {
      if (open) call("answer_agent", { id: open.id, text });
    }

    function stopReplying() {
      if (!replying) return false;
      replying = false;
      input.placeholder = PLACEHOLDER;
      return true;
    }

    function button(label, kind, press) {
      const made = document.createElement("button");
      made.type = "button";
      made.textContent = label;
      made.className = kind;
      // As on the ask-first card: the press must not reach the page.
      made.addEventListener("pointerdown", (event) => event.stopPropagation());
      made.addEventListener("click", (event) => {
        event.stopPropagation();
        press();
      });
      return made;
    }

    function buttons() {
      const row = document.createElement("div");
      row.className = "answers to-agent";
      for (const choice of open.choices) {
        row.append(button(choice, "choice", () => send(choice)));
      }
      const own = button("Type an answer", "own", () => {
        replying = true;
        input.placeholder = `Answer ${open.from}`;
        write();
      });
      const away = button("Not now", "own", () => send(null));
      away.title = "Put the question away without an answer";
      row.append(own, away);
      return row;
    }

    function draw() {
      card.replaceChildren();
      card.classList.add("answer-card", "ask-card");
      card.classList.remove("long");
      card.dataset.icon = "ask";
      card.dataset.ask = open.id;
      const picture = document.createElement("span");
      picture.className = "card-picture";
      picture.setAttribute("aria-hidden", "true");
      picture.textContent = "💬";
      const big = document.createElement("strong");
      big.className = "card-big";
      big.textContent = `${open.from} asks`;
      const text = document.createElement("span");
      text.className = "card-small card-question";
      text.tabIndex = 0;
      text.textContent = open.text;
      card.append(picture, big, text, buttons());
      card.setAttribute("aria-label", `${big.textContent}: ${open.text}`);
      hold();
    }

    function writeDown() {
      line = addLine("ask", `${open.from} asks: ${open.text}`);
      line.append(buttons());
    }

    // The question with this id is settled. Says whether it was this one.
    function asked(id) {
      if (open?.id !== id) return false;
      line?.querySelector(".answers")?.remove();
      open = null;
      line = null;
      stopReplying();
      return true;
    }

    return {
      show(event) {
        if (open) asked(open.id);
        open = event;
        writeDown();
        draw();
      },
      asked,
      waiting: () => open !== null,
      // Another card is gone: the open question is held up again.
      restore() {
        if (open) draw();
        return Boolean(open);
      },
      // The chat was emptied: the question goes back into it.
      again() {
        if (open) writeDown();
      },
      // Takes what was typed when it is the answer.
      take(text) {
        if (!replying || !open) return false;
        send(text);
        stopReplying();
        return true;
      },
      stopReplying,
    };
  }

  window.AlwaysBotQuestion = { attach };
})();
