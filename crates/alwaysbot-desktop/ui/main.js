// The window's side of AlwaysBot: draws what the engine says and passes on
// what the user does. All behavior (moods, timing, memory) lives in Rust.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const app = document.getElementById("app");
  const face = document.getElementById("face");
  const extra = document.getElementById("extra");
  const nameLabel = document.getElementById("name");
  const doing = document.getElementById("doing");
  const bubble = document.getElementById("bubble");
  const bubbleView = window.AlwaysBotFollow.follow(bubble);
  const cardView = document.getElementById("card");
  const choicesView = document.getElementById("choices");
  const head = document.getElementById("head");
  // Envelopes it carries: reminders and replies that came while away.
  const envelopes = window.AlwaysBotEnvelope.attach(head, (id) => call("open_envelope", { id }));
  const timers = window.AlwaysBotTimer.attach(head);
  // Headphones while the microphone is off, a sleep mask during
  // do-not-disturb, drawn as on the pet (character.js) and shown by class.
  {
    const whole = { x: 0, y: 0, width: head.offsetWidth || 208, height: head.offsetHeight || 150 };
    window.AlwaysBotCharacter.wear(
      // The window leaves 8 pixels above the card.
      { element: head, width: whole.width, height: whole.height, areaTop: 0, peak: 6 },
      { element: head, width: whole.width, height: whole.height },
      whole,
    );
  }
  window.AlwaysBotCharacter.live(face, ["blink", "breath", "shiver"]);
  const log = document.getElementById("log");
  const logView = window.AlwaysBotFollow.follow(log);
  const form = document.getElementById("form");
  const input = document.getElementById("input");
  const sendButton = document.getElementById("send");
  const toggle = document.getElementById("toggle");
  const dndButton = document.getElementById("dnd");
  const hideButton = document.getElementById("hide");
  const stopButton = document.getElementById("stop");
  const talkButton = document.getElementById("talk");
  const muteButton = document.getElementById("mute");

  const EXTRAS = { asleep: "z Z", surprised: "!", confused: "?" };

  let busy = false;
  // The "(sends when this reply is in)" line while a message waits in the box.
  let sendAfter = null;

  // The reply is in: send what waits in the box, as it reads now.
  function sendHeld() {
    sendAfter.remove();
    sendAfter = null;
    const text = input.value.trim();
    if (!text) return;
    input.value = "";
    sendText(text);
    // The box shrinks back to one line and the bot stops looking up.
    input.dispatchEvent(new Event("input"));
  }
  let stoppable = false;
  let expanded = false;
  // The chat entry the reply is streaming into.
  let streaming = null;
  // Pieces of a reply came and its end has not.
  let replying = false;
  // Whether replies are said out loud now.
  let speaks = false;
  // Questions about tool calls that wait for a yes or no, by id.
  const questions = new Map();

  const call = (command, args) =>
    invoke(command, args).catch((error) => console.error(command, error));
  // Source lines link to the user's notes, which open in their program;
  // web addresses open in the default browser.
  const openNote = window.AlwaysBotMarkdown.linkOpener(invoke, (error) => addLine("note", `(${error})`));

  // Only the parts that can be seen take clicks; the see-through rest of the
  // window lets them through to whatever is underneath. With the chat open
  // the whole window is in use.
  const SOLID = ["head", "buttons", "caption", "card", "choices", "bubble"].map((id) => document.getElementById(id));
  let lastAreas = "";
  function updateClickAreas() {
    const areas = expanded
      ? []
      : SOLID.map((part) => part.getBoundingClientRect())
          .filter((box) => box.width > 0 && box.height > 0)
          .map((box) => ({ x: box.x, y: box.y, width: box.width, height: box.height }));
    const key = JSON.stringify(areas);
    if (key === lastAreas) return;
    lastAreas = key;
    call("set_click_areas", { areas });
  }

  // A character's own move belongs to the pet; the face wiggles along.
  let ownMove = 0;
  let lastView = null;
  listen("face-move", () => {
    clearTimeout(ownMove);
    ownMove = setTimeout(() => {
      ownMove = 0;
      if (lastView) showFace(lastView);
    }, 2400);
    if (lastView) showFace(lastView);
  });

  head.append(window.AlwaysBotCharacter.popcorn());

  function showFace(view) {
    lastView = view;
    // Joining in with a song or a film; Rust says when. It is awake for it.
    const joining = ownMove ? null : view.joining;
    const mood = joining ? "neutral" : view.mood;
    const classes = [`mood-${mood}`];
    if (view.talking) classes.push("talking");
    if (view.trick) classes.push(`trick-${view.trick}`);
    else if (ownMove) classes.push("trick-wiggle");
    const wanted = classes.join(" ");
    // Leaving the classes alone keeps a running trick from starting over.
    if (face.className !== wanted) face.className = wanted;

    // Text-only chat is a way of talking, not a mute: no headphones for it.
    head.classList.toggle("gear-phones", Boolean(view.call || view.voice?.muted));
    head.classList.toggle("gear-mask", Boolean(view.dnd));
    head.classList.toggle("enjoys-music", joining?.what === "music");
    head.classList.toggle("enjoys-video", joining?.what === "video");
    head.classList.toggle("munching", Boolean(joining?.moves));
    head.classList.toggle("gear-asleep", view.mood === "asleep");

    // A cold room: a snowflake by the eyes and a shiver now and then.
    head.classList.toggle("shivering", Boolean(view.cold));
    extra.textContent = joining?.what === "music" ? "♪" : (EXTRAS[mood] ?? (view.cold ? "❄" : ""));
    nameLabel.textContent = view.name;
    document.title = view.name;
    const muted = Boolean(view.voice?.muted);
    doing.textContent = view.dnd
      ? `· do not disturb (${view.dnd})${view.private ? " · private" : ""}`
      : [view.doing, view.call ? "muted for a call" : muted ? "mic off" : "", view.text_only ? "text only" : "", view.private ? "private" : ""]
          .filter(Boolean)
          .map((part) => `· ${part}`)
          .join(" ");

    // Voice controls only make sense when the bot can hear and speak.
    talkButton.hidden = !view.voice;
    muteButton.hidden = !view.voice;
    muteButton.setAttribute("aria-pressed", String(muted));
    // A call mutes too, without touching this switch: the headphones show,
    // so the button says why.
    muteButton.title = muted
      ? "Microphone on"
      : view.call
        ? `Off for a call (${view.call}); click to keep it off afterward`
        : "Microphone off";
    if (view.voice) {
      talkButton.title = view.voice.wake_phrase
        ? `Talk now (or say "${view.voice.wake_phrase}")`
        : "Talk now (no wake word yet: teach it in Settings, Voice)";
    }
    stopButton.hidden = !view.stoppable;
    stoppable = view.stoppable;
    dndButton.setAttribute("aria-pressed", String(Boolean(view.dnd)));

    speaks = Boolean(view.voice?.voiced && !muted && !view.text_only);
    busy = view.busy;
    if (!busy && sendAfter) sendHeld();
    sendButton.textContent = busy ? "Stop" : "Send";
    updateClickAreas();
  }

  // A question with Allow and Deny buttons. The text is set as text, never
  // as markup: it holds what the model asked for.
  function askLine(id, text, offer) {
    const item = addLine("ask", text);
    item.append(window.AlwaysBotCard.answers((allow, always) => call("answer", { id, allow, always }), offer));
    questions.set(id, item);
    logView.update();
  }

  // A line in the chat that opens the Info Sheet, or the canvas, again.
  function sheetLine(title, canvas) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "sheet-link";
    const place = canvas ? "Canvas" : "Info Sheet";
    button.textContent = `${place}: ${title}`;
    button.title = `Open the ${place}`;
    button.addEventListener("click", () => call("show_sheet", { canvas }));
    return button;
  }

  // A note in brackets, its web addresses (a setup guide) as links.
  function noteText(text) {
    return window.AlwaysBotMarkdown.linkify(document.createElement("span"), `(${text})`, openNote);
  }

  function addLine(kind, text) {
    const item = document.createElement("li");
    item.className = kind;
    if (text instanceof Node) item.append(text);
    else item.textContent = text;
    window.AlwaysBotStamp.append(log, item);
    logView.update();
    return item;
  }

  // Holds up an answer card over the bubble. Said out loud, the card is
  // enough; the words are in the chat.
  function holdCard(card) {
    window.AlwaysBotCard.draw(cardView, card);
    cardView.hidden = false;
    cardView.classList.remove("raise");
    void cardView.offsetWidth;
    cardView.classList.add("raise");
    app.classList.toggle("card-voiced", speaks);
    updateClickAreas();
  }

  function dropCard() {
    cardView.hidden = true;
    cardView.replaceChildren();
    app.classList.remove("card-voiced");
    // A coding agent's question stays up until it is answered.
    question.restore();
    updateClickAreas();
  }

  // Closes the card. Said out loud, it stood in for the words, so they do
  // not come up in its place: they are in the chat.
  function closeCard() {
    if (app.classList.contains("card-voiced")) {
      if (replying) app.classList.add("card-closed");
      else bubble.textContent = "";
    }
    dropCard();
  }

  // A click closes a card, but not a question or something caught: those
  // wait for an answer, and their buttons put them away.
  function cardCloses() {
    return !cardView.dataset.ask && choicesView.hidden;
  }

  const question = window.AlwaysBotQuestion.attach({
    card: cardView,
    input,
    addLine,
    call,
    hold: () => {
      cardView.hidden = false;
      app.classList.remove("card-voiced");
      updateClickAreas();
    },
    write: () => {
      setExpanded(true);
      input.focus();
    },
  });

  function showChat(event) {
    if (["bot", "said", "shown", "card", "sheet"].includes(event.kind)) replying = true;
    switch (event.kind) {
      case "sheet":
        // A long answer went onto the Info Sheet: the bot holds up a page,
        // and the chat keeps a way back to it.
        streaming = null;
        addLine("sheet", sheetLine(event.title, event.canvas));
        holdCard({ icon: "note", big: event.canvas ? "Canvas" : "Info Sheet", small: event.title });
        break;
      case "caught":
        // Caught something dropped on it: it holds it up and offers what it
        // can do. What is typed or said next is about it.
        streaming = null;
        bubble.textContent = "";
        holdCard({ icon: "note", big: window.AlwaysBotDrop.short(event.label), small: event.preview });
        window.AlwaysBotDrop.choices(choicesView, event.choices, {
          choose: (id) => call("choose", { id }),
          ask: () => {
            setExpanded(true);
            input.placeholder = `Ask about ${event.label}`;
            input.focus();
          },
          letGo: () => call("let_go"),
        });
        choicesView.hidden = false;
        updateClickAreas();
        break;
      case "let_go":
        choicesView.hidden = true;
        choicesView.replaceChildren();
        input.placeholder = "Say something";
        dropCard();
        break;
      case "card":
        streaming = null;
        addLine("card", window.AlwaysBotCard.build(event));
        holdCard(event);
        break;
      case "you":
        streaming = null;
        app.classList.remove("card-closed");
        dropCard();
        bubble.textContent = "";
        bubbleView.jump();
        markBubble();
        addLine("you", event.text);
        logView.jump();
        break;
      case "bot":
      case "shown": {
        if (!streaming) streaming = addLine("bot", "");
        // Markdown in the reply is shown formatted, built from DOM nodes.
        // A shown line (a source, a link) goes on a line of its own.
        const text = window.AlwaysBotMarkdown.add(
          streaming,
          event.text,
          event.kind === "shown",
          openNote,
        );
        window.AlwaysBotMarkdown.render(bubble, text, openNote);
        logView.update();
        bubbleView.update();
        markBubble();
        break;
      }
      case "said":
        // Only said: the card that comes next has the same words.
        streaming = null;
        bubble.textContent = "";
        markBubble();
        break;
      case "on_card":
        // The card that comes next says it: the line goes again.
        streaming?.remove();
        streaming = null;
        bubble.textContent = "";
        markBubble();
        break;
      case "note":
        streaming = null;
        addLine("note", noteText(event.text));
        break;
      case "ask":
        // The face holds up the question: what it wants to use and where
        // that reaches. The chat has the same question in full.
        streaming = null;
        askLine(event.id, event.text, event.offer);
        window.AlwaysBotCard.drawAsk(cardView, event, (allow, always) =>
          call("answer", { id: event.id, allow, always }),
        );
        cardView.hidden = false;
        app.classList.remove("card-voiced");
        updateClickAreas();
        break;
      case "question":
        // A coding agent asks something: held up like a tool's question.
        streaming = null;
        bubble.textContent = "";
        question.show(event);
        break;
      case "asked":
        question.asked(event.id);
        questions.get(event.id)?.querySelector(".answers")?.remove();
        questions.delete(event.id);
        if (cardView.dataset.ask === event.id) dropCard();
        break;
      case "clear":
        // The conversation was cleared; its lines go with it.
        streaming = null;
        dropCard();
        bubble.textContent = "";
        log.replaceChildren();
        questions.clear();
        question.again();
        break;
      case "answered":
        // Who answered and where it runs, under the reply.
        streaming = null;
        addLine(event.away ? "origin away" : "origin", event.by);
        break;
      case "done":
        streaming = null;
        replying = false;
        if (app.classList.contains("card-closed")) {
          app.classList.remove("card-closed");
          bubble.textContent = "";
          updateClickAreas();
        }
        break;
      case "timers":
        timers.set(event.timers);
        break;
      case "envelope":
        envelopes.add(event);
        updateClickAreas();
        break;
      case "opened":
        envelopes.remove(event.id);
        if (event.what === "reply") setExpanded(true);
        updateClickAreas();
        break;
    }
  }

  // A fade at the top of the bubble while part of the answer is scrolled
  // out of sight above.
  function markBubble() {
    bubble.classList.toggle("more-above", bubble.scrollTop > 1);
  }
  bubble.addEventListener("scroll", markBubble);
  new ResizeObserver(markBubble).observe(bubble);
  bubble.title = "Open the chat to read the whole answer";
  cardView.addEventListener("pointerenter", () => {
    cardView.title = cardCloses() ? "Close" : "Open the chat";
  });
  cardView.addEventListener("click", (event) => {
    // A press on an answer that slipped off its button does nothing.
    if (event.target.closest?.(".answers")) return;
    call("touch");
    if (cardCloses()) closeCard();
    else setExpanded(true);
  });
  bubble.addEventListener("click", () => {
    // Selecting text is not a click to open.
    if (String(window.getSelection())) return;
    call("touch");
    setExpanded(true);
  });

  function setExpanded(open) {
    if (expanded === open) return;
    expanded = open;
    app.classList.toggle("expanded", open);
    app.classList.toggle("collapsed", !open);
    toggle.setAttribute("aria-expanded", String(open));
    toggle.title = open ? "Close chat" : "Open chat";
    // Growing: take clicks everywhere first. Shrinking: the areas follow
    // once the page has settled at its new size.
    if (open) updateClickAreas();
    call("set_expanded", { expanded: open });
    if (open) {
      // The reply it carried is in the chat now.
      const reply = envelopes.reply();
      if (reply) call("open_envelope", { id: reply });
      input.focus();
      // Open at the newest line, where the bot is talking now.
      logView.jump();
    }
  }

  // The buttons show while the pointer is in use over the window and go
  // away by themselves a moment later. A timer does the hiding because not
  // every desktop tells a window that the pointer has left it.
  const CONTROLS_MS = 3000;
  let controlsTimer = 0;
  function hideControls() {
    clearTimeout(controlsTimer);
    app.classList.remove("controls");
    updateClickAreas();
  }
  function showControls() {
    clearTimeout(controlsTimer);
    controlsTimer = setTimeout(hideControls, CONTROLS_MS);
    if (!app.classList.contains("controls")) {
      app.classList.add("controls");
      updateClickAreas();
    }
  }
  for (const kind of ["pointermove", "pointerdown", "focusin", "keydown"]) {
    document.addEventListener(kind, showControls);
  }
  document.documentElement.addEventListener("pointerleave", hideControls);
  window.addEventListener("blur", hideControls);

  toggle.addEventListener("click", () => {
    call("touch");
    setExpanded(!expanded);
  });
  dndButton.addEventListener("click", () => call("toggle_dnd"));
  document.getElementById("settings").addEventListener("click", () => call("open_settings"));
  document.getElementById("trust").addEventListener("click", () => call("open_trust", { view: "activity" }));
  stopButton.addEventListener("click", () => call("cancel"));
  talkButton.addEventListener("click", () => call("talk"));
  muteButton.addEventListener("click", () => call("toggle_mute"));
  hideButton.addEventListener("click", () => call("hide"));
  // Pet mode from the face, for desktops with no tray menu (stock GNOME).
  // The face hides only once the pet is on screen. If the desktop refuses
  // the pet, the face stays and the reason goes to the chat, so the chat
  // opens to show it.
  document.getElementById("pet").addEventListener("click", () => call("set_pet", { on: true }));
  // Why the pet did not appear. The page asks once it listens too: at a
  // start the pet may have been refused before that. Rust hands it out once.
  // Where the pet can only roam through XWayland (stock GNOME), the face
  // offers to start again that way, so nobody needs a terminal.
  function showRefusal() {
    invoke("take_pet_refusal")
      .then((answer) => {
        if (!answer) return;
        const [refusal, open] = answer;
        addLine("note", noteText(refusal.text));
        if (refusal.restart) offerRestart();
        if (open) setExpanded(true);
      })
      .catch((error) => console.error("take_pet_refusal", error));
  }
  function offerRestart() {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "restart-pet";
    button.textContent = "Restart as a pet";
    button.title = "Quit and start again through XWayland, as a pet";
    button.addEventListener("click", () => {
      button.disabled = true;
      button.textContent = "Restarting…";
      invoke("restart_as_pet").catch((error) => {
        button.disabled = false;
        button.textContent = "Restart as a pet";
        addLine("note", `(${error})`);
      });
    });
    addLine("note", button);
  }
  listen("pet-refused", showRefusal).then(showRefusal);
  face.addEventListener("mousedown", () => call("touch"));
  face.addEventListener("dblclick", () => setExpanded(!expanded));

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    // While a question waits, what is typed is the answer.
    const answering = questions.size > 0 && input.value.trim() !== "";
    const text = input.value.trim();
    if (busy && window.isStopCommand(text)) {
      input.value = "";
      call("send", { text });
      return;
    }
    // Typed after "Type an answer" on a coding agent's question.
    if (text && question.take(text)) {
      input.value = "";
      return;
    }
    if (busy && !answering) {
      // Enter with a message typed keeps it for when the reply is in; the
      // Stop button, Esc and Enter in an empty box stop the reply.
      if (text && event.submitter !== sendButton) {
        sendAfter ??= addLine("note", "(sends when this reply is in)");
        return;
      }
      call("cancel");
      return;
    }
    if (!text) return;
    input.value = "";
    if (answering) call("send", { text });
    else sendText(text);
  });

  const sendText = window.attachAbout({
    input, form, invoke, listen, trouble: (why) => addLine("note", why),
  });
  window.attachSlashCommands({ input, form, list: document.getElementById("suggest"), invoke });
  // After the "/" list, so it sees Enter first.
  window.attachGrowingInput({ input, form });

  let wasComposing = false;
  input.addEventListener("input", () => {
    // Writing to the bot makes it look up and listen; a chat command being
    // typed ("/" and the start of one) is not a message to it, so it does not.
    const composing = input.value.trim() !== "" && !input.value.startsWith("/");
    if (composing !== wasComposing) {
      wasComposing = composing;
      call("composing", { on: composing });
    }
  });

  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      if (question.stopReplying()) return;
      if (busy || stoppable) call("cancel");
      else setExpanded(false);
      return;
    }
    // Typing anywhere opens the chat and lands in the message box.
    const printable = event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey;
    if (printable && document.activeElement !== input) {
      setExpanded(true);
      input.focus();
    }
  });

  new ResizeObserver(updateClickAreas).observe(document.body);
  for (const part of SOLID) new ResizeObserver(updateClickAreas).observe(part);
  window.addEventListener("resize", updateClickAreas);

  // Things dropped on the face: it lights up while they hover over it.
  window.AlwaysBotDrop.attach(head, {
    over: (on) => app.classList.toggle("catching", on),
    refused: (text) => {
      bubble.textContent = text;
      markBubble();
      updateClickAreas();
    },
  });

  // The window's size: a corner to drag, Ctrl and the wheel over the face.
  window.AlwaysBotResize.attach({
    app,
    head,
    grips: document.querySelectorAll(".resize"),
    call,
    invoke,
    expanded: () => expanded,
  });

  listen("face", (event) => showFace(event.payload));
  listen("chat", (event) => showChat(event.payload));
  listen("open-chat", () => setExpanded(true));

  // Things this desktop does not let the app do, said once in the chat.
  invoke("startup_notes")
    .then((notes) => {
      for (const note of notes) addLine("note", noteText(note));
    })
    .catch((error) => console.error("startup_notes", error));

  // Ask for the face now that someone is listening.
  call("refresh");
  updateClickAreas();
})();
