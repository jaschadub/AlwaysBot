// Pet mode's side of the window: draws the pet where Rust says it is and
// passes on what the user does. Where the pet goes and what it does is
// decided in Rust (alwaysbot_core::roam); moods come from the same engine as
// the face's window.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const GAP = 8;
  // The pet's size and its pack's classes come with the character.
  let petWidth = 76;
  let petHeight = 104;
  let packClasses = "";

  const pet = document.getElementById("pet");
  const rope = document.getElementById("rope");
  const face = document.getElementById("face");
  const extra = document.getElementById("extra");
  const panel = document.getElementById("panel");
  const nameLabel = document.getElementById("name");
  const doing = document.getElementById("doing");
  const log = document.getElementById("log");
  const logView = window.AlwaysBotFollow.follow(log);
  const say = document.getElementById("say");
  const cardView = document.getElementById("card");
  const choicesView = document.getElementById("choices");
  // Envelopes it carries: reminders and replies that came while away.
  const envelopes = window.AlwaysBotEnvelope.attach(pet, (id) => call("open_envelope", { id }));
  const sayView = window.AlwaysBotFollow.follow(say);
  const form = document.getElementById("form");
  const input = document.getElementById("input");
  const sendButton = document.getElementById("send");
  const talkButton = document.getElementById("talk");
  const stopButton = document.getElementById("stop");
  const muteButton = document.getElementById("mute");
  const dndButton = document.getElementById("dnd");

  const EXTRAS = { asleep: "z Z", surprised: "!", confused: "?" };
  const KEEP_LINES = 8;
  // How long the bubble stays once a reply is over. After a spoken reply it
  // lingers a moment past the end of the voice; a reply that was only shown
  // gets time to be read, longer for a longer reply.
  const LINGER_MS = 2500;
  const READ_MIN_MS = 8000;
  const READ_MAX_MS = 30000;
  const READ_MS_PER_WORD = 250;

  let view = null;
  // The engine's last face; the pet's own act can override its mood.
  let bot = null;
  let busy = false;
  let stoppable = false;
  let chatOpen = false;
  let speaking = false;
  let bubbleTimer = null;
  // The reply's text is all in; the bubble waits only for the voice.
  let replyDone = false;
  // The bot's voice played this reply, or is playing it now.
  let voiced = false;
  let playing = false;
  let streaming = null;
  // The reply holds up an answer card.
  let carded = false;
  // Something dropped on the pet that it holds, waiting to hear what to do.
  let holdingItem = null;
  // Something is being dragged over the pet.
  let catching = false;
  // Whether the pet was told to stand still for a drop.
  let still = false;
  // A drop is on its way to Rust; it is caught or refused in a moment.
  let landing = 0;
  // It stands still while something is held over it or in its hands, so
  // it is not a moving target.
  function standStill() {
    const want = catching || holdingItem !== null || landing !== 0;
    if (want === still) return;
    still = want;
    call("pet_catching", { on: want });
  }
  // Questions about tool calls that wait for a yes or no, by id.
  const questions = new Map();
  let lastPanel = "";

  const call = (command, args) =>
    invoke(command, args).catch((error) => console.error(command, error));

  // ---- Where things are. The window moves with the pet; `view` has the
  // pet's place in the window and the window's place on the screen.

  function place(next) {
    view = next;
    pet.hidden = next.hidden;
    drawFace();
    pet.style.transform = `translate(${next.x - petWidth / 2}px, ${next.y - petHeight}px)`;
    pet.style.setProperty("--tilt", `${next.tilt ?? 0}deg`);
    drawRope(next.hidden ? null : next.rope);
    placePanel();
  }

  // The line from the pet's hand to its hook, as far as it has flown.
  function drawRope(line) {
    // An svg element has no `hidden` property; the attribute does it.
    rope.toggleAttribute("hidden", !line);
    if (!line) return;
    const x = line.hand_x + (line.anchor_x - line.hand_x) * line.shot;
    const y = line.hand_y + (line.anchor_y - line.hand_y) * line.shot;
    for (const part of rope.querySelectorAll("line")) {
      part.setAttribute("x1", line.hand_x);
      part.setAttribute("y1", line.hand_y);
      part.setAttribute("x2", x);
      part.setAttribute("y2", y);
    }
    const hook = rope.querySelector(".hook");
    hook.setAttribute("cx", x);
    hook.setAttribute("cy", y);
  }

  // The chat sits above the pet, or below it near the top of the screen;
  // the window was made the right size for it.
  function placePanel() {
    const showing = !panel.hidden && view && !view.hidden;
    if (!showing) {
      report(null);
      return;
    }
    const width = panel.offsetWidth;
    const height = panel.offsetHeight;
    const x = Math.max(0, Math.min(view.x - width / 2, window.innerWidth - width));
    const y = view.frame.below ? view.y + GAP : view.y - petHeight - GAP - height;
    panel.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
    report({ x: Math.round(x), y: Math.round(y), width, height });
  }

  // Tells Rust where the panel is, so that it takes clicks there.
  function report(area) {
    const key = JSON.stringify(area);
    if (key === lastPanel) return;
    lastPanel = key;
    call("pet_panel", { area });
  }

  function showPanel() {
    panel.classList.toggle("bubble-only", !chatOpen);
    panel.hidden = !(chatOpen || speaking);
    // A card said out loud needs no words under it: they are in the chat.
    panel.classList.toggle("card-voiced", carded && willSpeak(bot));
    drawFace();
    placePanel();
  }

  // Holds up an answer card over the pet's head.
  function holdCard(card) {
    window.AlwaysBotCard.draw(cardView, card);
    cardView.hidden = false;
    cardView.classList.remove("raise");
    // Restart the raise for a second card in a row.
    void cardView.offsetWidth;
    cardView.classList.add("raise");
    carded = true;
  }

  function dropCard() {
    carded = false;
    cardView.hidden = true;
    cardView.replaceChildren();
  }

  // Whether replies are said out loud now.
  function willSpeak(face) {
    return Boolean(face?.voice?.voiced && !face.voice.muted && !face.text_only);
  }

  // ---- Chat

  function openChat() {
    if (chatOpen) return;
    chatOpen = true;
    clearTimeout(bubbleTimer);
    call("pet_chat", { open: true });
    call("touch");
    // The reply it carried is in the chat now.
    const reply = envelopes.reply();
    if (reply) call("open_envelope", { id: reply });
    showPanel();
    // Open at the newest line, where the bot is talking now.
    logView.jump();
    input.focus();
  }

  function closeChat() {
    if (!chatOpen) return;
    chatOpen = false;
    call("pet_chat", { open: false });
    // A reply that ended while the chat was open goes now, not never.
    fadeBubble();
    showPanel();
  }

  // A question with Allow and Deny buttons. The text is set as text, never
  // as markup: it holds what the model asked for.
  function askLine(id, text) {
    const item = addLine("ask", text);
    item.append(window.AlwaysBotCard.answers((allow, always) => call("answer", { id, allow, always })));
    questions.set(id, item);
    logView.update();
  }

  // A line in the chat that opens the Info Sheet again.
  function sheetLine(title) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "sheet-link";
    button.textContent = `Info Sheet: ${title}`;
    button.title = "Open the Info Sheet";
    button.addEventListener("click", () => call("show_sheet"));
    return button;
  }

  function addLine(kind, text) {
    const item = document.createElement("li");
    item.className = kind;
    if (text instanceof Node) item.append(text);
    else item.textContent = text;
    log.append(item);
    while (log.children.length > KEEP_LINES) log.firstElementChild.remove();
    logView.update();
    return item;
  }

  function showBubble() {
    if (!speaking || replyDone) {
      // A new reply, perhaps while the last one still lingers.
      replyDone = false;
      voiced = playing;
    }
    speaking = true;
    clearTimeout(bubbleTimer);
    showPanel();
  }

  // Whether the bot's voice is playing now. With a voice the mouth moves
  // exactly while it plays (presence.rs); without one it is only drawn.
  function voicePlaying(face) {
    return Boolean(face?.talking && face.voice?.voiced && !face.voice.muted && !face.text_only);
  }

  // Hides the bubble once the reply is complete and the voice has stopped:
  // after it was said to the end, talked over or stopped.
  function fadeBubble() {
    clearTimeout(bubbleTimer);
    if (!speaking || !replyDone || playing) return;
    let wait = LINGER_MS;
    if (!voiced) {
      const words = say.textContent.split(/\s+/).filter(Boolean).length;
      wait = Math.min(READ_MAX_MS, Math.max(READ_MIN_MS, words * READ_MS_PER_WORD));
    }
    bubbleTimer = setTimeout(() => {
      speaking = false;
      dropCard();
      showPanel();
    }, wait);
  }

  // A fade at the top of the bubble while part of the reply is scrolled out
  // of sight above, as on the face's bubble.
  function markSay() {
    say.classList.toggle("more-above", say.scrollTop > 1);
  }
  say.addEventListener("scroll", markSay);
  new ResizeObserver(markSay).observe(say);
  say.title = "Open the chat to read the whole answer";
  cardView.title = "Open the chat";
  cardView.addEventListener("click", openChat);
  say.addEventListener("click", () => {
    // Selecting text is not a click to open.
    if (String(window.getSelection())) return;
    openChat();
  });

  function showChat(event) {
    switch (event.kind) {
      case "you":
        streaming = null;
        dropCard();
        say.textContent = "";
        sayView.jump();
        markSay();
        addLine("you", event.text);
        logView.jump();
        break;
      case "bot": {
        if (!streaming) streaming = addLine("bot", "");
        // Markdown in the reply is shown formatted, built from DOM nodes.
        const text = window.AlwaysBotMarkdown.add(streaming, event.text);
        window.AlwaysBotMarkdown.render(say, text, null);
        logView.update();
        showBubble();
        sayView.update();
        markSay();
        break;
      }
      case "note":
        streaming = null;
        addLine("note", `(${event.text})`);
        break;
      case "sheet":
        // A long answer went onto the Info Sheet: the bot holds up a page,
        // and the chat keeps a way back to it.
        streaming = null;
        addLine("sheet", sheetLine(event.title));
        holdCard({ icon: "note", big: "Info Sheet", small: event.title });
        showBubble();
        break;
      case "caught":
        // Caught something dropped on it: it holds it up and offers what it
        // can do. What is typed or said next is about it.
        streaming = null;
        holdingItem = event.label;
        clearTimeout(landing);
        landing = 0;
        standStill();
        replyDone = false;
        say.textContent = "";
        holdCard({ icon: "note", big: window.AlwaysBotDrop.short(event.label), small: event.preview });
        window.AlwaysBotDrop.choices(choicesView, event.choices, {
          choose: (id) => call("choose", { id }),
          ask: () => {
            openChat();
            input.placeholder = `Ask about ${event.label}`;
            input.focus();
          },
          letGo: () => call("let_go"),
        });
        choicesView.hidden = false;
        speaking = true;
        clearTimeout(bubbleTimer);
        showPanel();
        break;
      case "let_go":
        holdingItem = null;
        standStill();
        choicesView.hidden = true;
        choicesView.replaceChildren();
        input.placeholder = "Say something";
        dropCard();
        if (!streaming) {
          speaking = false;
          replyDone = true;
        }
        showPanel();
        break;
      case "card":
        streaming = null;
        addLine("card", window.AlwaysBotCard.build(event));
        holdCard(event);
        showBubble();
        break;
      case "ask":
        // The pet stops and holds up the question: what it wants to use
        // and where that reaches. The chat has the same question in full.
        streaming = null;
        askLine(event.id, event.text);
        window.AlwaysBotCard.drawAsk(cardView, event, (allow, always) =>
          call("answer", { id: event.id, allow, always }),
        );
        cardView.hidden = false;
        carded = true;
        replyDone = false;
        showBubble();
        break;
      case "asked":
        questions.get(event.id)?.querySelector(".answers")?.remove();
        questions.delete(event.id);
        if (cardView.dataset.ask === event.id) dropCard();
        showPanel();
        break;
      case "clear":
        // The conversation was cleared; its lines go with it.
        streaming = null;
        dropCard();
        say.textContent = "";
        log.replaceChildren();
        questions.clear();
        break;
      case "answered":
        // Who answered and where it runs, under the reply.
        streaming = null;
        addLine(event.away ? "origin away" : "origin", event.by);
        break;
      case "done":
        streaming = null;
        replyDone = true;
        fadeBubble();
        break;
      case "envelope":
        envelopes.add(event);
        break;
      case "opened":
        envelopes.remove(event.id);
        if (event.what === "reply") openChat();
        break;
    }
    placePanel();
  }

  function drawFace() {
    // Falling, being carried or performing shows on the face, whatever the
    // mood. The body does the tricks; only a wink is the face's own.
    const own = view?.mood ?? (catching ? "excited" : null);
    const mood = own ?? window.AlwaysBotCharacter.moodFor(view?.act, bot?.mood ?? "neutral");
    const classes = [`mood-${mood}`];
    if (!own && bot?.talking) classes.push("talking");
    if (bot?.trick === "wink") classes.push("trick-wink");
    const wanted = classes.join(" ");
    // Leaving the classes alone keeps a running trick from starting over.
    if (face.className !== wanted) face.className = wanted;
    if (view) {
      const trick = view.trick ? ` trick-${view.trick}` : "";
      // Arms up while it holds a card over its head.
      const holding = (carded && speaking && !chatOpen) || catching ? " holding" : "";
      const wantedPet =
        `act-${view.act} ${view.facing} mood-${mood}${trick}${holding} ${packClasses}`.trim();
      if (pet.className !== wantedPet) pet.className = wantedPet;
    }
    extra.textContent = EXTRAS[mood] ?? "";
  }

  // The chosen character pack, read and checked in Rust.
  function useCharacter(spec) {
    packClasses = window.AlwaysBotCharacter.build(pet, face, spec);
    petWidth = spec.width;
    petHeight = spec.height;
    pet.className = "";
    if (view) place(view);
  }

  function showFace(next) {
    bot = next;
    const nowPlaying = voicePlaying(next);
    if (nowPlaying !== playing) {
      playing = nowPlaying;
      if (playing && speaking) voiced = true;
      fadeBubble();
    }
    drawFace();
    nameLabel.textContent = next.name;
    document.title = next.name;
    const muted = Boolean(next.voice?.muted);
    doing.textContent = next.dnd
      ? `· do not disturb (${next.dnd})`
      : `· ${next.doing}${next.call ? " · muted for a call" : muted ? " · mic off" : ""}${next.text_only ? " · text only" : ""}`;
    talkButton.hidden = !next.voice;
    muteButton.hidden = !next.voice;
    muteButton.setAttribute("aria-pressed", String(muted));
    if (next.voice) {
      talkButton.title = next.voice.wake_phrase
        ? `Talk now (or say "${next.voice.wake_phrase}")`
        : "Talk now";
    }
    dndButton.setAttribute("aria-pressed", String(Boolean(next.dnd)));
    busy = next.busy;
    stoppable = next.stoppable;
    stopButton.hidden = !stoppable;
    pet.title = stoppable ? "Click to stop" : "Click to talk, drag to carry";
    sendButton.textContent = busy ? "Stop" : "Send";
  }

  // ---- The mouse: a click opens the chat, a drag carries the pet.

  let press = null;
  const onScreen = (x, y) => ({ x: x + view.frame.left, y: y + view.frame.top });
  let carryFrame = 0;
  let carryTo = null;

  pet.addEventListener("mousedown", (event) => {
    if (event.button !== 0) return;
    event.preventDefault();
    press = { x: event.clientX, y: event.clientY, moved: false };
  });

  document.addEventListener("mousemove", (event) => {
    if (!press) return;
    if (!press.moved) {
      if (Math.hypot(event.clientX - press.x, event.clientY - press.y) < 4) return;
      press.moved = true;
      call("pet_grab", onScreen(press.x, press.y));
      call("touch");
    }
    carryTo = onScreen(event.clientX, event.clientY);
    if (!carryFrame) {
      carryFrame = requestAnimationFrame(() => {
        carryFrame = 0;
        if (carryTo) call("pet_carry", carryTo);
      });
    }
  });

  document.addEventListener("mouseup", () => {
    if (!press) return;
    const moved = press.moved;
    press = null;
    if (moved) {
      call("pet_drop");
    } else if (stoppable && !chatOpen) {
      // A click while it talks stops it; the next click opens the chat.
      call("cancel");
    } else if (chatOpen) {
      closeChat();
    } else {
      openChat();
    }
  });

  // ---- Controls

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    // While a question waits, what is typed is the answer.
    const answering = questions.size > 0 && input.value.trim() !== "";
    if (busy && !answering) {
      call("cancel");
      return;
    }
    const text = input.value.trim();
    if (!text) return;
    input.value = "";
    call("send", { text });
  });

  window.attachSlashCommands({ input, form, list: document.getElementById("suggest"), invoke });

  let wasComposing = false;
  input.addEventListener("input", () => {
    const composing = input.value.length > 0;
    if (composing !== wasComposing) {
      wasComposing = composing;
      call("composing", { on: composing });
    }
  });

  talkButton.addEventListener("click", () => call("talk"));
  stopButton.addEventListener("click", () => call("cancel"));
  muteButton.addEventListener("click", () => call("toggle_mute"));
  dndButton.addEventListener("click", () => call("toggle_dnd"));
  document.getElementById("settings").addEventListener("click", () => call("open_settings"));
  document.getElementById("window").addEventListener("click", () => call("set_pet", { on: false }));
  document.getElementById("close").addEventListener("click", closeChat);

  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    if (busy || stoppable) call("cancel");
    else closeChat();
  });

  new ResizeObserver(placePanel).observe(panel);

  // Things dropped on the pet: it reaches up while they hover over it.
  window.AlwaysBotDrop.attach(pet, {
    over: (on) => {
      catching = on;
      standStill();
      drawFace();
    },
    landed: () => {
      clearTimeout(landing);
      landing = setTimeout(() => {
        landing = 0;
        standStill();
      }, 5000);
    },
    refused: (text) => {
      clearTimeout(landing);
      landing = 0;
      standStill();
      say.textContent = text;
      showBubble();
      replyDone = true;
      fadeBubble();
    },
  });

  listen("character", (event) => useCharacter(event.payload));
  listen("pet", (event) => place(event.payload));
  listen("face", (event) => showFace(event.payload));
  listen("chat", (event) => showChat(event.payload));
  listen("open-chat", openChat);

  invoke("character")
    .then(useCharacter)
    .catch((error) => console.error("character", error))
    .finally(() => call("refresh"));
})();
