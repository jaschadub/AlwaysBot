// Pet mode's side of the window: draws the pet where Rust says it is and
// passes on what the user does. Where the pet goes and what it does is
// decided in Rust (alwaysbot_core::roam); moods come from the same engine as
// the face's window.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const GAP = 8;
  // The pet's size as drawn (its pack's size times the pet size the user
  // chose) and its pack's classes come with the character.
  let petWidth = 76;
  let petHeight = 104;
  let petScale = 1;
  let packClasses = "";
  let spec = null;
  // The move playing now, as "name take", so a repeat starts over.
  let playingMove = "";

  const pet = document.getElementById("pet");
  const rope = document.getElementById("rope");
  const chute = document.getElementById("chute");
  const gadget = document.getElementById("gadget");
  const props = document.getElementById("props");
  const shower = document.getElementById("shower");
  const visitor = document.getElementById("visitor");
  const visitorFace = document.getElementById("visitor-face");
  const puff = document.getElementById("puff");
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
  const timers = window.AlwaysBotTimer.attach(pet);
  const sayView = window.AlwaysBotFollow.follow(say);
  const form = document.getElementById("form");
  const input = document.getElementById("input");
  const sendButton = document.getElementById("send");
  const talkButton = document.getElementById("talk");
  const stopButton = document.getElementById("stop");
  const muteButton = document.getElementById("mute");
  const dndButton = document.getElementById("dnd");
  const grip = document.getElementById("grip");

  // Blinks, twitches and breaths while it rests.
  for (const [body, itsFace] of [[pet, face], [visitor, visitorFace]]) {
    const unseen = () => body.hidden;
    window.AlwaysBotCharacter.live(body, ["breath", "ear", "tail", "shiver"], unseen);
    window.AlwaysBotCharacter.live(itsFace, ["blink", "breath"], unseen);
  }

  const EXTRAS = { asleep: "z Z", surprised: "!", confused: "?" };
  // Enough lines to fill a chat made as tall as the screen.
  const KEEP_LINES = 100;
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
  let chatOpen = false;
  // The chat was asked for while the pet was in the air or mid-stunt: it
  // opens once the pet is back on its feet. Until then the window is the
  // stunt's and has no room for it, and it would ride along.
  let chatWaits = false;
  // The chat was open when the pet was picked up: it comes back once the
  // pet is put down, unless it was put away.
  let chatAfterCarry = false;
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
  // The user closed what was over the pet's head: the rest of this reply
  // goes to the chat only.
  let closed = false;
  // Until when the pet looks up at a notification (a timestamp).
  let noticedUntil = 0;
  let noticedTimer = null;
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
  // The chat's height as the user chose it by dragging its edge, or null
  // for its usual size. Rust remembers it and sizes the window for it.
  const CHAT_MIN = 150;
  let chatHeight = null;
  let resize = null;

  const call = (command, args) =>
    invoke(command, args).catch((error) => console.error(command, error));

  // The song that plays, with the player's buttons, under the chat. The
  // title is shown only; the engine keeps none of it.
  const song = document.getElementById("song");
  const songText = song.querySelector(".song-text");
  const songFull = document.getElementById("song-full");
  function showSong(event) {
    song.hidden = !event.title;
    document.getElementById("song-title").textContent = event.title;
    document.getElementById("song-artist").textContent = event.artist ? `· ${event.artist}` : "";
    document.getElementById("song-play").textContent = event.playing ? "⏸" : "▶";
    songFull.textContent = event.artist ? `${event.title} · ${event.artist}` : event.title || "";
    songText.setAttribute("aria-label", songFull.textContent);
    if (!songFull.hidden) showSongFull();
  }
  // A long title is cut short with "…"; pointing at it, or tabbing to it,
  // shows the whole title and artist above the line.
  function showSongFull() {
    songFull.hidden = songText.scrollWidth <= songText.clientWidth;
  }
  const hideSongFull = () => (songFull.hidden = true);
  songText.addEventListener("mouseenter", showSongFull);
  songText.addEventListener("focus", showSongFull);
  songText.addEventListener("mouseleave", hideSongFull);
  songText.addEventListener("blur", hideSongFull);
  for (const button of song.querySelectorAll("button[data-button]")) {
    button.addEventListener("click", () => {
      call("music_button", { button: button.dataset.button }).catch(() => {});
    });
  }
  // Source lines link to the user's notes, which open in their program;
  // web addresses open in the default browser.
  const openNote = window.AlwaysBotMarkdown.linkOpener(invoke, (error) => addLine("note", `(${error})`));

  // ---- Where things are. The window moves with the pet; `view` has the
  // pet's place in the window and the window's place on the screen.
  //
  // `frames` are the window's latest places, newest last. Rust tells the
  // page of a new place a moment before the window gets there, so the pet
  // is drawn for the place the window is at now: the newest of the
  // window's present size. Otherwise, as the window grows to the whole
  // screen when the pet is picked up, the pet would flash somewhere else.

  const frames = [];

  function noteFrame(frame) {
    const last = frames[frames.length - 1];
    if (
      last &&
      last.left === frame.left &&
      last.top === frame.top &&
      last.width === frame.width &&
      last.height === frame.height
    ) {
      return;
    }
    frames.push(frame);
    // Drop the oldest place first, but keep the newest of each size: a
    // window that is slow to change size (a stunt ending while the pet
    // goes on moving) is still found by its size, however many places
    // came since.
    while (frames.length > 4) {
      const sameSize = (a, b) => a.width === b.width && a.height === b.height;
      const old = frames.findIndex((f, i) => frames.slice(i + 1).some((g) => sameSize(f, g)));
      frames.splice(old >= 0 && frames.length <= 6 ? old : 0, 1);
    }
  }

  // How far a frame's size is from the window's: a desktop with a
  // fractional scale may give the window a pixel more or less than asked.
  const sizeGap = (frame) =>
    Math.abs(frame.width - window.innerWidth) + Math.abs(frame.height - window.innerHeight);
  const SIZE_SLACK = 8;

  function windowNow() {
    let best = frames.at(-1);
    for (let i = frames.length - 1; i >= 0; i -= 1) {
      if (sizeGap(frames[i]) < sizeGap(best)) best = frames[i];
    }
    return best && sizeGap(best) <= SIZE_SLACK ? best : frames.at(-1);
  }

  let told = null;

  // Acts in which the pet flies, swings or rides away from where it stood.
  const TRAVELS = new Set([
    "shoot", "reel", "swing", "thrown", "slide", "parachute",
    "hop", "roll", "load", "loaded", "fired", "rig", "zip", "inflate", "rise", "pop",
    "strap", "copter", "bonk",
    "shower", "blowdry",
  ]);

  function place(next) {
    told = next;
    noteFrame(next.frame);
    const now = windowNow();
    const dx = next.frame.left - now.left;
    const dy = next.frame.top - now.top;
    next = {
      ...next,
      x: next.x + dx,
      y: next.y + dy,
      rope: next.rope && {
        ...next.rope,
        hand_x: next.rope.hand_x + dx,
        hand_y: next.rope.hand_y + dy,
        anchor_x: next.rope.anchor_x + dx,
        anchor_y: next.rope.anchor_y + dy,
      },
      chute: next.chute && {
        ...next.chute,
        x: next.chute.x + dx,
        y: next.chute.y + dy,
        harness_x: next.chute.harness_x + dx,
        harness_y: next.chute.harness_y + dy,
      },
      props: (next.props ?? []).map((prop) => ({
        ...prop,
        points: prop.points.map(([x, y]) => [x + dx, y + dy]),
      })),
      visitor: next.visitor && { ...next.visitor, x: next.visitor.x + dx, y: next.visitor.y + dy },
    };
    // A stunt that takes the pet across the screen folds the chat away, as
    // carrying it does, so the chat does not ride along; a click on the pet
    // opens it again with what was typed still there.
    if (chatOpen && TRAVELS.has(next.act) && !TRAVELS.has(view?.act)) closeChat();
    view = next;
    pet.hidden = next.hidden || gone;
    drawFace();
    drawAt(next.x, next.y);
    if (next.act === "held") drawHeld();
    pet.style.setProperty("--tilt", `${next.tilt ?? 0}deg`);
    drawRope(next.hidden ? null : next.rope);
    drawChute(next.hidden ? null : next.chute, next.tilt ?? 0);
    drawProps(next.hidden ? [] : next.props);
    showVisitor(next.hidden ? null : next.visitor);
    if (next.magic) playMagic(next.magic, next);
    placePanel();
    if (chatAfterCarry && next.act !== "held") {
      chatAfterCarry = false;
      // openChat waits for the landing when the pet was dropped or thrown.
      if (!next.parked && !next.hidden) openChat();
    }
    if (chatWaits && !next.aloft && next.act !== "held") openChat();
  }

  // ---- Puffs of smoke. The pet appears in one when it starts and
  // vanishes in one when the app quits, the same for every character and
  // size. Rust holds the pet still while the smoke clears; each puff comes
  // with a take, so one that is told again is not played twice. A new kind
  // needs a class here and its keyframes in pet.css.
  // Moving to another monitor or workspace has no puff: desktop switches
  // are always seamless.
  const MAGIC_MS = { appear: 800, vanish: 900 };
  const stillMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  let magicTake = 0;
  let magicTimer = null;
  // The pet is vanishing, and once the puff is over, it is gone: nothing
  // brings it back but a new start.
  let vanished = false;
  let gone = false;

  function playMagic(magic, at) {
    if (magic.take === magicTake) return;
    magicTake = magic.take;
    const vanish = magic.kind === "vanish";
    const look = magic.kind;
    if (vanish) {
      vanished = true;
      panel.hidden = true;
      clearTimeout(bubbleTimer);
    }
    if (stillMotion() || at.hidden || !MAGIC_MS[magic.kind]) {
      if (vanish) {
        gone = true;
        pet.hidden = true;
        call("pet_vanished");
      }
      return;
    }
    // The puff is centered on the pet's middle and a good deal bigger
    // than the pet, whatever its shape and size.
    const size = Math.max(petWidth, petHeight) * 1.5;
    puff.style.setProperty("--puff", `${size}px`);
    puff.style.left = `${at.x}px`;
    puff.style.top = `${at.y - petHeight / 2}px`;
    for (const kind of ["appear", "vanish"]) {
      puff.classList.remove(kind);
      pet.classList.remove(`magic-${kind}`);
    }
    // Restart the animations even when the same kind played last.
    void puff.offsetWidth;
    puff.hidden = false;
    puff.classList.add(look);
    pet.classList.add(`magic-${look}`);
    clearTimeout(magicTimer);
    magicTimer = setTimeout(() => {
      puff.hidden = true;
      puff.classList.remove(look);
      if (vanish) {
        gone = true;
        pet.hidden = true;
        call("pet_vanished");
      } else {
        pet.classList.remove(`magic-${look}`);
      }
    }, MAGIC_MS[magic.kind]);
  }

  // The parachute: a striped dome on lines down to the pet's shoulders. It
  // tips a little with the sway. Once the pet is down it folds away where
  // it last was.
  let chuteShown = false;
  let foldTimer = null;

  function drawChute(open, tilt) {
    if (!open) {
      if (chuteShown) {
        chuteShown = false;
        chute.classList.add("folding");
        clearTimeout(foldTimer);
        foldTimer = setTimeout(() => {
          chute.classList.remove("folding");
          chute.toggleAttribute("hidden", true);
        }, 450);
      }
      return;
    }
    clearTimeout(foldTimer);
    chute.classList.remove("folding");
    chute.toggleAttribute("hidden", false);
    chuteShown = true;
    const { x, y, width, height } = open;
    const half = width / 2;
    const [left, right] = [x - half, x + half];
    const top = y - height;
    // The rim scallops up a little between the lines.
    const dip = height * 0.18;
    const parts = {
      dome: `M${left},${y} C${left},${top - height * 0.3} ${right},${top - height * 0.3} ${right},${y} Q${x + half / 2},${y - dip} ${x},${y} Q${x - half / 2},${y - dip} ${left},${y} Z`,
      gore: `M${x - width / 7},${y - dip * 0.5} C${x - width / 8},${top} ${x + width / 8},${top} ${x + width / 7},${y - dip * 0.5} Q${x},${y - dip * 1.4} ${x - width / 7},${y - dip * 0.5} Z`,
      rim: `M${left},${y} Q${x - half / 2},${y - dip} ${x},${y} Q${x + half / 2},${y - dip} ${right},${y}`,
    };
    for (const [name, d] of Object.entries(parts)) chute.querySelector(`.${name}`).setAttribute("d", d);
    for (const [side, end] of [["left", left], ["right", right]]) {
      for (const line of chute.querySelectorAll(`.${side}`)) {
        line.setAttribute("x1", end);
        line.setAttribute("y1", y);
        line.setAttribute("x2", open.harness_x);
        line.setAttribute("y2", open.harness_y);
      }
    }
    // The canopy tips the other way from the pet, a little, about its
    // middle; the lines stay on the pet.
    const canopy = chute.querySelector(".canopy");
    canopy.style.transformOrigin = `${x}px ${open.harness_y}px`;
    canopy.style.rotate = `${(-tilt * 0.25).toFixed(2)}deg`;
  }

  // ---- The big stunts' props, drawn afresh each step from what Rust
  // says (alwaysbot_core::roam::PropView), the same for every character.
  // Sizes go by the pet's height (`size`) and its height over the robot's
  // (`scale`), so they fit a small or a large pet.
  const SVG = "http://www.w3.org/2000/svg";

  function shape(parent, name, attributes) {
    const element = document.createElementNS(SVG, name);
    for (const [key, value] of Object.entries(attributes)) {
      element.setAttribute(key, typeof value === "number" ? value.toFixed(1) : value);
    }
    parent.append(element);
    return element;
  }

  function group(parent, className, attributes = {}) {
    return shape(parent, "g", { class: className, ...attributes });
  }

  // Where a character's hands are with its arms out on the helicopter
  // backpack's handles, from the middle of its feet, in the pack's own
  // units: the left one, then the right one, for a pet facing right. The
  // arms turn this far about their pivots (pet.css, act-copter); a claw is
  // drawn pointing up already. A character without either has the handles
  // come down beside it.
  const ARMS_OUT = 105;
  function raisedHands(spec) {
    const place = (part) => {
      let [x, y] = [part.x, part.y];
      for (let up = part.parent; up; ) {
        const parent = spec.parts.find((p) => p.name === up);
        if (!parent) break;
        x += parent.x;
        y += parent.y;
        up = parent.parent;
      }
      return [x, y];
    };
    const spots = [];
    for (const part of spec.parts) {
      const [x, y] = place(part);
      if (part.role === "arm") {
        const way = part.side === "left" ? -1 : 1;
        const reach = 0.92 * (part.height - part.pivot[1]);
        const angle = (ARMS_OUT * Math.PI) / 180;
        spots.push([
          x + part.pivot[0] + way * reach * Math.sin(angle) - spec.width / 2,
          y + part.pivot[1] + reach * Math.cos(angle) - spec.height,
        ]);
      } else if (part.role === "claw") {
        spots.push([x + part.width / 2 - spec.width / 2, y + 0.3 * part.height - spec.height]);
      }
    }
    spots.sort((a, b) => a[0] - b[0]);
    if (spots.length < 2) {
      return [[-0.5 * spec.width, -0.55 * spec.height], [0.5 * spec.width, -0.55 * spec.height]];
    }
    return [spots[0], spots[spots.length - 1]];
  }
  let hands = [[-38, -60], [38, -60]];
  let rotorTurn = 0;

  // How far along `t` is between two moments, eased, from 0 to 1.
  function between(t, from, to) {
    const share = Math.max(0, Math.min(1, (t - from) / (to - from)));
    return share * share * (3 - 2 * share);
  }

  function drawProps(list) {
    props.replaceChildren();
    drawShower(list.find((prop) => prop.kind === "shower"));
    const worn = list.find((prop) => prop.kind === "copter" && !prop.phase.startsWith("broken"));
    gadget.toggleAttribute("hidden", !worn);
    if (worn) drawCopter(worn);
    for (const prop of list) {
      if (prop === worn) continue;
      const layer = group(props, `prop ${prop.kind} phase-${prop.phase}`, {
        opacity: Math.max(0, Math.min(1, prop.fade)),
      });
      const draw = PROPS[prop.kind];
      if (draw) draw(layer, prop);
    }
  }

  const PROPS = {
    // Wheels where it stands, the barrel tipped up the way it fires.
    cannon(layer, prop) {
      const [ax, ay] = prop.points[0];
      const length = prop.size;
      const way = prop.facing === "left" ? -1 : 1;
      const wheel = 0.22 * length;
      const cy = ay - wheel;
      // Rolls in from behind.
      const shift = -(1 - prop.t) * 1.4 * length * way;
      const body = group(layer, "body", {
        transform: `translate(${(ax + shift).toFixed(1)} ${cy.toFixed(1)})`,
        opacity: Math.min(1, prop.t * 1.5),
      });
      const barrel = group(body, "barrel", {
        transform: `scale(${way} 1) rotate(${-prop.angle})`,
      });
      const thick = 0.46 * length;
      shape(barrel, "path", {
        class: "metal",
        d: `M${-0.3 * length},${-thick / 2} L${length},${-thick * 0.42} L${length},${thick * 0.42} L${-0.3 * length},${thick / 2} Q${-0.45 * length},0 ${-0.3 * length},${-thick / 2} Z`,
      });
      shape(barrel, "rect", {
        class: "band",
        x: length * 0.88,
        y: -thick * 0.5,
        width: length * 0.12,
        height: thick,
        rx: thick * 0.12,
      });
      shape(barrel, "rect", {
        class: "band",
        x: length * 0.2,
        y: -thick * 0.52,
        width: length * 0.08,
        height: thick * 1.04,
        rx: thick * 0.1,
      });
      if (prop.phase === "fuse") {
        shape(barrel, "circle", { class: "spark", cx: -0.4 * length, cy: -thick * 0.3, r: 3 * prop.scale + 2 });
      }
      shape(body, "circle", { class: "wheel", cx: 0, cy: 0, r: wheel });
      for (let i = 0; i < 3; i += 1) {
        const a = (i * Math.PI) / 3;
        shape(body, "line", {
          class: "spoke",
          x1: Math.cos(a) * wheel,
          y1: Math.sin(a) * wheel,
          x2: -Math.cos(a) * wheel,
          y2: -Math.sin(a) * wheel,
        });
      }
      shape(body, "circle", { class: "hub", cx: 0, cy: 0, r: wheel * 0.25 });
      if (prop.u > 0 && prop.u < 1) {
        const angle = (prop.angle * Math.PI) / 180;
        const mx = ax + way * length * Math.cos(angle);
        const my = cy - length * Math.sin(angle);
        const smoke = group(layer, "smoke", { opacity: 1 - prop.u });
        const puffs = [[0, 0, 0.35], [0.35, -0.25, 0.28], [0.5, 0.2, 0.25], [0.15, -0.5, 0.22], [-0.2, -0.3, 0.2]];
        for (const [px, py, r] of puffs) {
          const grow = 0.6 + prop.u * 1.6;
          shape(smoke, "circle", {
            cx: mx + way * px * length * grow,
            cy: my + py * length * grow,
            r: r * length * grow,
          });
        }
        if (prop.u < 0.35) {
          shape(layer, "circle", { class: "flash", cx: mx, cy: my, r: 0.3 * length * (1 - prop.u) });
        }
      }
    },

    // A pole on each window top and the line between them, with the
    // handle the pet holds.
    zipline(layer, prop) {
      const [[sx, sy], [ex, ey], [hx, hy]] = prop.points;
      const pole = prop.size;
      const width = 1.5 + 1.5 * prop.scale;
      const rising = Math.min(1, prop.u);
      shape(layer, "line", { class: "pole", x1: sx, y1: sy + pole, x2: sx, y2: sy + pole * (1 - rising), "stroke-width": width * 2.2 });
      const lx = sx + (ex - sx) * prop.t;
      const ly = sy + (ey - sy) * prop.t;
      if (prop.t > 0) {
        shape(layer, "line", { class: "shade", x1: sx, y1: sy, x2: lx, y2: ly, "stroke-width": width + 2 });
        shape(layer, "line", { class: "cord", x1: sx, y1: sy, x2: lx, y2: ly, "stroke-width": width });
      }
      // The far pole is there once the line gets to it.
      const far = Math.max(0, (prop.t - 0.85) / 0.15);
      if (far > 0) {
        shape(layer, "line", { class: "pole", x1: ex, y1: ey + pole, x2: ex, y2: ey + pole * (1 - far), "stroke-width": width * 2.2 });
      }
      for (const [x, y] of [[sx, sy], [ex, ey]]) {
        if (x === ex && far <= 0) continue;
        shape(layer, "circle", { class: "knot", cx: x, cy: y, r: width * 1.4 });
      }
      if (prop.phase === "zip") {
        const r = 4 + 2 * prop.scale;
        const drop = 0.1 * pole;
        shape(layer, "circle", { class: "trolley", cx: hx, cy: hy, r });
        shape(layer, "line", { class: "strap", x1: hx, y1: hy, x2: hx - r, y2: hy + drop });
        shape(layer, "line", { class: "strap", x1: hx, y1: hy, x2: hx + r, y2: hy + drop });
        shape(layer, "line", { class: "grip", x1: hx - 2 * r, y1: hy + drop, x2: hx + 2 * r, y2: hy + drop, "stroke-width": width * 2 });
      }
    },

    // On a string from the hand; bursting into scraps when it pops.
    balloon(layer, prop) {
      const [[hx, hy], [cx, cy]] = prop.points;
      const r = prop.size;
      if (prop.u > 0) {
        const burst = group(layer, "burst", { opacity: 1 - prop.u });
        for (let i = 0; i < 9; i += 1) {
          const a = (i / 9) * Math.PI * 2;
          const reach = r * (0.6 + 1.2 * prop.u);
          shape(burst, "path", {
            class: "scrap",
            d: `M${cx + Math.cos(a) * reach},${cy + Math.sin(a) * reach} l${Math.cos(a + 1) * r * 0.25},${Math.sin(a + 1) * r * 0.25} l${Math.cos(a - 0.6) * r * 0.2},${Math.sin(a - 0.6) * r * 0.2} Z`,
          });
          shape(burst, "line", {
            class: "pow",
            x1: cx + Math.cos(a + 0.35) * r * 0.4,
            y1: cy + Math.sin(a + 0.35) * r * 0.4,
            x2: cx + Math.cos(a + 0.35) * r * (0.9 + prop.u),
            y2: cy + Math.sin(a + 0.35) * r * (0.9 + prop.u),
          });
        }
        return;
      }
      const bottom = cy + r;
      shape(layer, "path", {
        class: "string",
        d: `M${hx},${hy} Q${(hx + cx) / 2 + r * 0.25},${(hy + bottom) / 2} ${cx},${bottom + 3}`,
      });
      shape(layer, "path", {
        class: "knot",
        d: `M${cx - r * 0.12},${bottom + r * 0.12} L${cx},${bottom - 1} L${cx + r * 0.12},${bottom + r * 0.12} Z`,
      });
      shape(layer, "ellipse", { class: "skin", cx, cy, rx: r * 0.9, ry: r });
      shape(layer, "ellipse", {
        class: "shine",
        cx: cx - r * 0.35,
        cy: cy - r * 0.4,
        rx: r * 0.16,
        ry: r * 0.28,
        transform: `rotate(25 ${(cx - r * 0.35).toFixed(1)} ${(cy - r * 0.4).toFixed(1)})`,
      });
    },

    // The helicopter backpack once it has crashed; while the pet wears
    // it, drawCopter draws it.
    copter: copterWreck,

    // A little pennant run up its pole.
    flag(layer, prop) {
      const [fx, fy] = prop.points[0];
      const pole = prop.size;
      const way = prop.facing === "left" ? -1 : 1;
      const width = 1.5 + 1.2 * prop.scale;
      shape(layer, "line", { class: "staff", x1: fx, y1: fy, x2: fx, y2: fy - pole, "stroke-width": width });
      shape(layer, "circle", { class: "finial", cx: fx, cy: fy - pole, r: width * 1.3 });
      const top = fy - pole * (0.3 + 0.68 * prop.t) + width;
      const tall = 0.3 * pole;
      const cloth = group(layer, "cloth", {
        transform: `translate(${fx.toFixed(1)} ${top.toFixed(1)}) scale(${way} 1)`,
      });
      shape(cloth, "path", {
        class: "pennant",
        d: `M0,0 Q${tall * 0.8},${-tall * 0.12} ${tall * 1.5},${tall * 0.1} Q${tall * 0.9},${tall * 0.4} ${tall * 1.4},${tall * 0.75} Q${tall * 0.7},${tall * 0.62} 0,${tall} Z`,
      });
      shape(cloth, "circle", { class: "star", cx: tall * 0.55, cy: tall * 0.45, r: tall * 0.14 });
    },
  };

  const ROTOR_UP = 1.36;
  const WRECK_SECONDS = 3.5;

  // The helicopter backpack: two fuel pods at the pet's back, a mast up
  // behind its head with the rotor on top, and a handle on a bent arm
  // coming down into each hand. Everything leans with the pet, about its
  // feet. The rotor sits ROTOR_UP pet heights up, as Rust has it.
  //
  // It is worn for many seconds, so a step in flight changes as little as
  // it can: where it is and how it leans (moved whole, not drawn again),
  // the three paths of the rotor and, near the end, the smoke.
  const lean = gadget.querySelector(".lean");
  const [smoke, frame, rotor] = ["smoke", "frame", "rotor"].map((name) => gadget.querySelector(`svg.${name}`));
  const [blur, shades, blades, tips] = ["blur", "shade", "blade", "tip"].map((name) => rotor.querySelector(`.${name}`));
  let frameDrawn = "";
  let smoking = false;

  function drawCopter(prop) {
    const [fx, fy] = prop.points[0];
    gadget.style.transform = `translate(${fx}px, ${fy}px)`;
    lean.style.transform = `rotate(${prop.angle.toFixed(2)}deg)`;
    const turned = view?.facing === "left" && Boolean(spec?.mirror);
    const wanted = [prop.t, turned, spec?.id, petScale, prop.size].join();
    if (wanted !== frameDrawn) {
      frameDrawn = wanted;
      drawFrame(prop, turned);
    }
    drawRotor(prop);
    drawSmoke(prop.u);
  }

  // The parts that keep still in flight; drawn again while they unfold and
  // when the pet turns round.
  function drawFrame({ t, size: span, scale }, turned) {
    const h = petHeight;
    const w = petWidth;
    const top = -ROTOR_UP * h;
    frame.replaceChildren();
    const mast = between(t, 0.2, 0.42);
    if (mast > 0) {
      const tip = -0.5 * h + (top + 0.5 * h) * mast;
      shape(frame, "line", { class: "shade", x1: 0, y1: -0.5 * h, x2: 0, y2: tip, "stroke-width": 0.075 * h });
      shape(frame, "line", { class: "mast", x1: 0, y1: -0.5 * h, x2: 0, y2: tip, "stroke-width": 0.045 * h });
    }

    // The pods pop out from behind the pet, a little too far at first.
    const out = between(t, 0, 0.12) * (1 + 0.18 * Math.sin(Math.PI * between(t, 0.08, 0.22)));
    copterPods(frame, 0, -0.36 * h, w, h, out);

    // The handles swing down from under the rotor.
    const down = between(t, 0.55, 0.78);
    if (down > 0) {
      const spots = turned ? hands.map(([x, y]) => [-x, y]).reverse() : hands;
      const from = top + 0.1 * h;
      for (const [side, spot] of [[-1, spots[0]], [1, spots[1]]]) {
        const hx = spot[0] * petScale;
        const hy = spot[1] * petScale;
        // Tucked up along the rotor before, and out and round on the way.
        const x = side * 0.12 * w + (hx - side * 0.12 * w) * down + side * 0.18 * w * Math.sin(Math.PI * down);
        const y = from + (hy - from) * down;
        // Bent out round the head, whose sides may hide the hands.
        const bow = side * Math.max(Math.abs(x), (0.1 + 0.48 * down) * w);
        const mid = from + (y - from) * 0.5;
        const d = `M0,${from} Q${bow},${from} ${bow},${mid} Q${bow},${y} ${x},${y}`;
        shape(frame, "path", { class: "shade", d, "stroke-width": 0.055 * h });
        shape(frame, "path", { class: "tube", d, "stroke-width": 0.03 * h });
        const grip = 0.075 * h;
        shape(frame, "line", { class: "shade", x1: x - 0.4 * side * grip, y1: y, x2: x + 1.6 * side * grip, y2: y, "stroke-width": 0.085 * h });
        shape(frame, "line", { class: "grip", x1: x - 0.4 * side * grip, y1: y, x2: x + 1.6 * side * grip, y2: y, "stroke-width": 0.06 * h });
      }
    }

    // What of the rotor does not change as it turns.
    rotor.toggleAttribute("hidden", t <= 0.4);
    rotor.style.top = `${top}px`;
    blur.setAttribute("rx", span);
    blur.setAttribute("ry", 0.13 * span);
    blur.setAttribute("opacity", 0.9 * between(t, 0.72, 1));
    shades.setAttribute("stroke-width", 0.07 * h);
    blades.setAttribute("stroke-width", 0.045 * h);
    tips.setAttribute("stroke-width", 0.045 * h);
    rotor.querySelector(".hub").setAttribute("r", 0.055 * h);
    const nut = rotor.querySelector(".nut");
    nut.setAttribute("cy", -0.045 * h);
    nut.setAttribute("r", 1.5 + 1.2 * scale);
  }

  // The blades fold out, then spin up to a blur.
  function drawRotor({ t, u, size: span }) {
    const open = between(t, 0.4, 0.58);
    if (open <= 0) return;
    const spin = between(t, 0.72, 1);
    rotorTurn += spin * (u > 0 ? 0.75 + 0.35 * Math.sin(rotorTurn * 3) : 1.1);
    // Folded blades hang down along the mast.
    const droop = (1 - open) * 0.4 * petHeight;
    let whole = "";
    let ends = "";
    for (let i = 0; i < 4; i += 1) {
      const turn = rotorTurn + (i * Math.PI) / 2;
      const x = Math.cos(turn) * span * open;
      const y = Math.sin(turn) * 0.13 * span * open + droop;
      whole += `M0,0L${x.toFixed(1)},${y.toFixed(1)}`;
      ends += `M${(0.84 * x).toFixed(1)},${(0.84 * y).toFixed(1)}L${x.toFixed(1)},${y.toFixed(1)}`;
    }
    shades.setAttribute("d", whole);
    blades.setAttribute("d", whole);
    tips.setAttribute("d", ends);
  }

  // Out of control: smoke streams off the pods.
  function drawSmoke(u) {
    if (u <= 0) {
      if (smoking) smoke.replaceChildren();
      smoking = false;
      return;
    }
    const h = petHeight;
    if (!smoking) {
      smoking = true;
      smoke.replaceChildren();
      for (let i = 0; i < 6; i += 1) shape(smoke, "circle", { class: "puff" });
    }
    for (const [i, puff] of [...smoke.children].entries()) {
      const age = (i + ((rotorTurn * 0.35) % 1)) / 6;
      puff.setAttribute("cx", (Math.sin(i * 2.4) * 0.3 * petWidth * (1 + age)).toFixed(1));
      puff.setAttribute("cy", (-0.3 * h + age * 0.55 * h).toFixed(1));
      puff.setAttribute("r", ((0.06 + 0.13 * age) * h).toFixed(1));
      puff.setAttribute("opacity", ((1 - age) * 0.75 * u).toFixed(2));
    }
  }

  // The two pods of the helicopter backpack with the pack between them,
  // about its middle.
  function copterPods(parent, x, y, w, h, grown) {
    const pack = group(parent, "pack", {
      transform: `translate(${x.toFixed(1)} ${y.toFixed(1)}) scale(${grown.toFixed(3)})`,
    });
    const wide = Math.max(0.5 * w, 0.42 * h);
    const pod = 0.17 * h;
    const tall = 0.42 * h;
    shape(pack, "rect", { class: "case", x: -wide + pod / 2, y: -0.3 * tall, width: 2 * wide - pod, height: 0.6 * tall, rx: 4 });
    for (const side of [-1, 1]) {
      const left = side * (wide - pod / 2) - pod / 2;
      shape(pack, "rect", { class: "pod", x: left, y: -tall / 2, width: pod, height: tall, rx: pod / 2 });
      shape(pack, "rect", { class: "stripe", x: left, y: -0.12 * tall, width: pod, height: 0.16 * tall });
    }
  }

  // After the crash: a burst where the rotor hit, then its blades, handles,
  // pack and a few nuts fly off, tumble and drop out of sight.
  function copterWreck(layer, prop) {
    const [hx, hy] = prop.points[1];
    const [fx, fy] = prop.points[0];
    const { size: span } = prop;
    const h = petHeight;
    const s = prop.u * WRECK_SECONDS;
    const fast = Math.max(0.8, Math.min(1.3, prop.scale));
    // Off the side it hit, or both ways from the top.
    const away = prop.phase === "broken-top" ? 0 : prop.facing === "left" ? 1 : -1;
    const piece = (x, y, vx, vy, spin, gravity = 900) =>
      group(layer, "piece", {
        transform: `translate(${(x + (away ? away * Math.abs(vx) : vx) * fast * s).toFixed(1)} ${(y + vy * fast * s + (gravity * s * s) / 2).toFixed(1)}) rotate(${(spin * s).toFixed(1)})`,
      });
    const blades = [[-260, -40, 640], [310, 10, -720], [-120, 60, -560], [170, -90, 800]];
    for (const [vx, vy, spin] of blades) {
      const blade = piece(hx, hy + 6, vx, vy, spin, 520);
      const half = span * 0.42;
      shape(blade, "line", { class: "shade", x1: -half, y1: 0, x2: half, y2: 0, "stroke-width": 0.07 * h });
      shape(blade, "line", { class: "blade", x1: -half, y1: 0, x2: half, y2: 0, "stroke-width": 0.045 * h });
      shape(blade, "line", { class: "tip", x1: half * 0.7, y1: 0, x2: half, y2: 0, "stroke-width": 0.045 * h });
    }
    for (const [vx, vy, spin] of [[-190, 20, 500], [210, -30, -460]]) {
      const handle = piece(hx, hy + 0.3 * h, vx, vy, spin);
      const d = `M0,${-0.2 * h} Q${0.16 * h},${-0.1 * h} ${0.05 * h},${0.12 * h}`;
      shape(handle, "path", { class: "shade", d, "stroke-width": 0.055 * h });
      shape(handle, "path", { class: "tube", d, "stroke-width": 0.03 * h });
      shape(handle, "line", { class: "grip", x1: -0.03 * h, y1: 0.12 * h, x2: 0.12 * h, y2: 0.12 * h, "stroke-width": 0.06 * h });
    }
    copterPods(piece(fx, fy - 0.4 * h, 60, -60, 200), 0, 0, petWidth, h, 1);
    for (let i = 0; i < 5; i += 1) {
      const nut = piece(hx, hy + 8, Math.sin(i * 2.1) * 380, -60 - 50 * i, 300);
      shape(nut, "circle", { class: "nut", cx: 0, cy: 0, r: 2 + 1.2 * prop.scale });
    }
    if (s < 0.35) {
      const burst = group(layer, "burst", { opacity: 1 - s / 0.35 });
      for (let i = 0; i < 10; i += 1) {
        const a = (i / 10) * Math.PI * 2;
        const near = span * (0.25 + s);
        const far = span * (0.6 + 1.6 * s) * (i % 2 ? 0.75 : 1);
        shape(burst, "line", {
          class: "pow",
          x1: hx + Math.cos(a) * near,
          y1: hy + Math.sin(a) * near,
          x2: hx + Math.cos(a) * far,
          y2: hy + Math.sin(a) * far,
        });
      }
    }
  }

  // ---- The binary shower. Rust says where the shower head, the dryer and
  // the pet are and what runs; the digits are drawn from that here, as the
  // pet's steps are too far apart for something that falls this fast. The
  // window is a small one at the side of the screen for all of it, and the
  // digits are two pictures copied about, so it costs little.
  const spray = shower.querySelector(".spray");
  const dryer = shower.querySelector(".dryer");
  const rain = shower.querySelector("canvas");
  const RAIN_GAP_MS = 28;
  // Falling at once, stuck to the pet, and on the floor around it.
  const FALLING = 34;
  const STUCK_MOST = 60;
  const FLOOR = 16;
  // Seconds the pour takes to cover the pet.
  const COVERED = 3;
  // null, or what the shower under way needs from frame to frame.
  let wash = null;

  function drawShower(prop) {
    shower.toggleAttribute("hidden", !prop);
    if (!prop) {
      if (wash) cancelAnimationFrame(wash.frame);
      wash = null;
      return;
    }
    if (!wash) startShower(prop);
    if (prop.phase !== wash.prop.phase) wash.since[prop.phase] = performance.now();
    wash.prop = prop;
    // Slid in from the side; the head and the dryer end past it.
    const side = prop.facing === "left" ? -1 : 1;
    const [[hx, hy], [mx, my], [ex]] = prop.points;
    const back = Math.abs(ex - hx) + 0.6 * prop.size;
    spray.style.transform = `translate(${hx + side * back * (1 - prop.t)}px, ${hy}px)`;
    dryer.style.transform = `translate(${mx + side * back * (1 - prop.u)}px, ${my}px)`;
  }

  function startShower(prop) {
    const unit = prop.size;
    const side = prop.facing === "left" ? -1 : 1;
    const [[hx], [mx], [ex]] = prop.points;
    wash = { prop, since: { [prop.phase]: performance.now() }, frame: 0, last: 0, coat: coatOf(unit), digits: digitsOf(unit) };
    drawSpray(side, Math.abs(ex - hx), unit);
    drawDryer(side, Math.abs(ex - mx), unit);
    const tick = (now) => {
      if (!wash) return;
      if (now - wash.last >= RAIN_GAP_MS) {
        wash.last = now;
        drawRain();
      }
      wash.frame = requestAnimationFrame(tick);
    };
    wash.frame = requestAnimationFrame(tick);
  }

  // The shower head about the middle of its underside, on a pipe to the
  // side of the screen `reach` away.
  function drawSpray(side, reach, unit) {
    spray.replaceChildren();
    const art = group(spray, "art", { transform: `scale(${side} 1)` });
    const r = 0.3 * unit;
    const bend = 0.16 * unit;
    const top = -0.42 * unit;
    const pipe = `M0,${-0.16 * unit} L0,${top + bend} Q0,${top} ${bend},${top} L${reach + unit},${top}`;
    shape(art, "path", { class: "edge", d: pipe, "stroke-width": 0.12 * unit + 3 });
    shape(art, "path", { class: "pipe", d: pipe, "stroke-width": 0.12 * unit });
    shape(art, "path", { class: "gleam", d: `M${bend},${top - 0.025 * unit} L${reach + unit},${top - 0.025 * unit}`, "stroke-width": 0.025 * unit });
    shape(art, "path", {
      class: "rose",
      d: `M${-r},${-0.03 * unit} Q${-0.8 * r},${-0.2 * unit} 0,${-0.22 * unit} Q${0.8 * r},${-0.2 * unit} ${r},${-0.03 * unit} Z`,
    });
    shape(art, "rect", { class: "plate", x: -r, y: -0.06 * unit, width: 2 * r, height: 0.06 * unit, rx: 0.03 * unit });
  }

  // The end of a hair dryer about the middle of its mouth.
  function drawDryer(side, reach, unit) {
    dryer.replaceChildren();
    const art = group(dryer, "art", { transform: `scale(${side} 1)` });
    const far = reach + unit;
    const [mouth, neck, wide] = [0.15 * unit, 0.13 * unit, 0.24 * unit];
    shape(art, "path", {
      class: "case",
      d: `M${0.22 * unit},${-neck} Q${0.36 * unit},${-wide} ${0.6 * unit},${-wide} L${far},${-wide} L${far},${wide} L${0.6 * unit},${wide} Q${0.36 * unit},${wide} ${0.22 * unit},${neck} Z`,
    });
    shape(art, "path", { class: "gleam", d: `M${0.42 * unit},${-0.13 * unit} L${far},${-0.13 * unit}`, "stroke-width": 0.04 * unit });
    shape(art, "path", {
      class: "nozzle",
      d: `M0,${-mouth} L${0.24 * unit},${-neck - 0.03 * unit} L${0.24 * unit},${neck + 0.03 * unit} L0,${mouth} Z`,
    });
    shape(art, "ellipse", { class: "mouth", cx: 0, cy: 0, rx: 0.035 * unit, ry: mouth });
    shape(art, "rect", { class: "ring", x: 0.22 * unit, y: -neck - 0.045 * unit, width: 0.06 * unit, height: 2 * neck + 0.09 * unit, rx: 0.02 * unit });
  }

  // A number from 0 to 1 that is always the same for the same `n`.
  function chance(n) {
    const x = Math.sin(n * 127.1 + 311.7) * 43758.5453;
    return x - Math.floor(x);
  }

  // The oval that fills `share` of a box of the pack's, `box` in `part` (or
  // the part's own), from the middle of the pet's feet.
  function ovalOf(part, box, share) {
    let [x, y] = [part.x + (box?.x ?? 0), part.y + (box?.y ?? 0)];
    let root = part;
    while (root.parent) {
      const up = spec.parts.find((p) => p.name === root.parent);
      if (!up) break;
      x += up.x;
      y += up.y;
      root = up;
    }
    const { width, height } = box ?? part;
    const cx = x + width / 2 - spec.width / 2;
    // The head and what is on it stay as they are when the pet turns.
    const turned = view?.facing === "left" && spec.mirror && !["head", "antenna"].includes(root.role);
    return {
      x: (turned ? -cx : cx) * petScale,
      y: (y + height / 2 - spec.height) * petScale,
      rx: (share / 2) * width * petScale,
      ry: (share / 2) * height * petScale,
    };
  }

  // What the pet's body looks like to the shower, by its pack's larger
  // parts, and spots on it for digits to stick to: all over but its eyes.
  function coatOf(unit) {
    const parts = spec?.parts ?? [];
    const ovals = parts
      .filter((part) => ["head", "torso", "bulb"].includes(part.role))
      .map((part) => ovalOf(part, null, 0.88));
    const holder = parts.find((part) => part.name === spec.face.part);
    const eyes = holder && ovalOf(holder, spec.face, 0.72);
    if (!ovals.length) {
      ovals.push({ x: 0, y: -0.5 * petHeight, rx: 0.38 * petWidth, ry: 0.42 * petHeight });
    }
    // Spread evenly: each takes the place farthest from the others of a few.
    const area = ovals.reduce((sum, o) => sum + Math.PI * o.rx * o.ry, 0);
    const count = Math.min(STUCK_MOST, Math.round(area / (0.0135 * unit * unit)));
    const spots = [];
    for (let i = 0; i < count; i += 1) {
      let best = null;
      for (let k = 0; k < 10; k += 1) {
        const n = i * 40 + k * 4;
        let pick = chance(n) * area;
        const oval = ovals.find((o) => (pick -= Math.PI * o.rx * o.ry) <= 0) ?? ovals[0];
        const turn = chance(n + 1) * Math.PI * 2;
        const out = Math.sqrt(chance(n + 2));
        const spot = { x: oval.x + Math.cos(turn) * out * oval.rx, y: oval.y + Math.sin(turn) * out * oval.ry };
        if (eyes && Math.hypot((spot.x - eyes.x) / eyes.rx, (spot.y - eyes.y) / eyes.ry) < 1) continue;
        spot.gap = Math.min(...spots.map((s) => Math.hypot(s.x - spot.x, s.y - spot.y)), 1e6);
        if (!best || spot.gap > best.gap) best = spot;
      }
      if (best) spots.push(best);
    }
    // The highest point of the body over x, or null beside it.
    const topAt = (x) => {
      let top = null;
      for (const o of ovals) {
        const off = (x - o.x) / (1.1 * o.rx);
        if (Math.abs(off) >= 1) continue;
        const y = o.y - 1.1 * o.ry * Math.sqrt(1 - off * off);
        if (top === null || y < top) top = y;
      }
      return top;
    };
    const half = Math.max(...ovals.map((o) => Math.abs(o.x) + o.rx));
    return { spots, topAt, half };
  }

  // The digits' pictures: a one and a zero in two colors, outlined so that
  // they show on any desktop.
  function digitsOf(unit) {
    const ratio = Math.min(2, window.devicePixelRatio || 1);
    const size = Math.max(10, 0.155 * unit);
    const cell = Math.ceil(size * 1.4 * ratio);
    const sheet = document.createElement("canvas");
    sheet.width = 4 * cell;
    sheet.height = cell;
    const pen = sheet.getContext("2d");
    const mono = document.documentElement.style.getPropertyValue("--mono") || "monospace";
    pen.font = `800 ${size * ratio}px ${mono}`;
    pen.textAlign = "center";
    pen.textBaseline = "middle";
    pen.lineJoin = "round";
    pen.lineWidth = 0.22 * size * ratio;
    pen.strokeStyle = "#08322b";
    for (let i = 0; i < 4; i += 1) {
      pen.fillStyle = i < 2 ? "#4dffa6" : "#7fe9ff";
      const at = (i + 0.5) * cell;
      pen.strokeText(String(i % 2), at, cell / 2);
      pen.fillText(String(i % 2), at, cell / 2);
    }
    return { sheet, cell, ratio, size };
  }

  function drawRain() {
    const { prop, since, coat, digits } = wash;
    const { ratio, cell, sheet, size } = digits;
    const [wide, high] = [Math.round(window.innerWidth * ratio), Math.round(window.innerHeight * ratio)];
    if (rain.width !== wide || rain.height !== high) {
      rain.width = wide;
      rain.height = high;
    }
    const pen = rain.getContext("2d");
    pen.setTransform(1, 0, 0, 1, 0, 0);
    pen.clearRect(0, 0, wide, high);
    const now = performance.now();
    const seconds = (phase) => (since[phase] === undefined ? 0 : (now - since[phase]) / 1000);
    const unit = prop.size;
    const side = prop.facing === "left" ? -1 : 1;
    const [[hx, hy], [mx, my], [, ground]] = prop.points;
    // Turned, stretched and faded copies of the pictures.
    const digit = (which, x, y, alpha, turn = 0, stretch = 1) => {
      if (alpha <= 0) return;
      const [c, s] = [Math.cos(turn) * ratio, Math.sin(turn) * ratio];
      pen.setTransform(c, s, -s * stretch, c * stretch, x * ratio, y * ratio);
      pen.globalAlpha = Math.min(1, alpha);
      const half = cell / ratio / 2;
      pen.drawImage(sheet, (which % 4) * cell, 0, cell, cell, -half, -half, 2 * half, 2 * half);
    };

    const pouring = seconds("pour");
    const stopped = since.drip === undefined ? Infinity : (since.drip - since.pour) / 1000;
    const fall = 5.2 * unit;
    const rest = ground - 0.42 * size;

    // Pouring: each digit falls from the head, on to the pet or past it,
    // bounces off a little, and starts over as another one.
    if (since.pour !== undefined && pouring < stopped + 1) {
      const PERIOD = 0.62;
      for (let i = 0; i < FALLING; i += 1) {
        const at = pouring - (i / FALLING) * PERIOD;
        const round = Math.floor(at / PERIOD);
        if (round < 0 || round * PERIOD + (i / FALLING) * PERIOD > stopped) continue;
        const age = at - round * PERIOD;
        const seed = i * 53 + round * 977;
        const lane = 2 * chance(seed) - 1;
        const x0 = hx + lane * 0.27 * unit;
        const drift = lane * 0.42 * unit * (1 + coat.half / unit);
        const which = Math.floor(chance(seed + 1) * 4);
        // Where it comes down, by where it is halfway.
        const mid = x0 + drift * 0.22;
        const top = coat.topAt(mid - view.x);
        const down = top === null ? rest : view.y + top;
        const reach = Math.max(0, down - hy);
        const lands = (-1.2 * unit + Math.sqrt(1.44 * unit * unit + 2 * fall * reach)) / fall;
        if (age < lands) {
          digit(which, x0 + drift * age, hy + 1.2 * unit * age + (fall * age * age) / 2, 1, 0, 1.15);
        } else {
          const after = age - lands;
          const way = Math.sign(mid - view.x) || 1;
          const hop = 0.9 * unit * after - 2.6 * unit * after * after;
          digit(which, x0 + drift * lands + way * 0.75 * unit * after, down - hop, 1 - after / 0.26, way * after * 5);
        }
      }
    }

    // On the pet and on the floor, until the wind takes them, the ones
    // nearest the dryer first.
    const wind = seconds("blow");
    const stand = hx;
    const lean = ((view.tilt ?? 0) * Math.PI) / 180;
    const [cos, sin] = [Math.cos(lean), Math.sin(lean)];
    const gone = (n, which, x, y, turn, shown) => {
      // How far inland of the dryer, 0 to 1 over the pet and past it.
      const far = Math.max(0, (side * (mx - x)) / (2 * coat.half + 0.5 * unit));
      const leaves = 0.1 + 1.15 * far + 0.45 * chance(n + 5);
      const flown = since.blow === undefined ? 0 : wind - leaves;
      if (flown <= 0) {
        // Tugged at before it goes.
        const tug = wind > 0 ? Math.sin(now / 28 + n) * 0.012 * unit : 0;
        digit(which, x + tug, y, shown, turn);
        return;
      }
      const speed = (1.6 + 1.4 * chance(n + 6)) * unit;
      const away = speed * flown + 1.8 * unit * flown * flown;
      const lift = (0.75 * chance(n + 7) - 0.15) * unit;
      const wave = Math.sin(flown * 9 + n) * 0.07 * unit * Math.min(1, 4 * flown);
      digit(which, x - side * away, Math.min(rest, y - lift * flown + wave), 1.25 - away / (2.7 * unit), turn - side * flown * (5 + 6 * chance(n + 8)));
    };
    if (since.pour !== undefined) {
      const wet = Math.min(pouring, stopped);
      coat.spots.forEach((spot, i) => {
        const came = (i / coat.spots.length) * COVERED + 0.25;
        if (wet < came) return;
        const n = 5000 + i * 17;
        const y = spot.y;
        gone(n, i + (i >> 2), view.x + spot.x * cos - y * sin, view.y + spot.x * sin + y * cos, (chance(n) - 0.5) * 0.9 + lean, (wet - came) * 8);
      });
      for (let i = 0; i < FLOOR; i += 1) {
        const came = (i / FLOOR) * COVERED + 0.5;
        if (wet < came) continue;
        const n = 9000 + i * 17;
        const way = i % 2 ? 1 : -1;
        const x = stand + way * coat.half * (0.35 + 0.95 * chance(n + 1));
        gone(n, i, x, rest - (i % 3 === 0 ? 0.35 * size : 0), (chance(n) - 0.5) * 2.2, (wet - came) * 8);
      }
    }

    // The wind itself: a few streaks out of the mouth.
    if (prop.phase === "blow") {
      pen.setTransform(ratio, 0, 0, ratio, 0, 0);
      pen.lineCap = "round";
      for (let i = 0; i < 7; i += 1) {
        const run = (wind * 1.9 + i * 0.37) % 1;
        const spread = ((i - 3) / 3) * (0.12 + 0.3 * run) * unit;
        const x = mx - side * (0.08 + 2.3 * run) * unit;
        const y = my + spread + Math.sin(run * 7 + i) * 0.03 * unit;
        const long = side * (0.2 + 0.2 * Math.sin(Math.PI * run)) * unit;
        pen.globalAlpha = 0.85 * Math.sin(Math.PI * Math.min(1, run + 0.08)) * Math.min(1, wind * 4);
        for (const [color, width] of [["#2d5561", 4], ["#e9fbff", 2]]) {
          pen.strokeStyle = color;
          pen.lineWidth = (width * unit) / 104;
          pen.beginPath();
          pen.moveTo(x, y);
          pen.quadraticCurveTo(x - long / 2, y + 0.03 * unit * Math.sin(i + 6 * run), x - long, y);
          pen.stroke();
        }
      }
    }
    pen.globalAlpha = 1;
  }

  // ---- A visitor: another of the user's characters, built from its own
  // pack (Rust checks it, as for the pet) at the pet's size.
  let visitorId = null;
  let visitorSpec = null;
  let visitorClasses = "";
  let visitorAsked = null;

  function showVisitor(guest) {
    if (!guest) {
      visitor.hidden = true;
      return;
    }
    if (guest.id !== visitorId) {
      visitor.hidden = true;
      if (visitorAsked === guest.id) return;
      visitorAsked = guest.id;
      invoke("character", { id: guest.id })
        .then((next) => {
          if (visitorAsked !== guest.id) return;
          visitorSpec = next;
          visitorId = guest.id;
          visitorClasses = window.AlwaysBotCharacter.build(visitor, visitorFace, next);
          if (view) showVisitor(view.visitor);
        })
        .catch((error) => console.error("visitor", error));
      return;
    }
    const width = visitorSpec.width * petScale;
    const height = visitorSpec.height * petScale;
    visitor.style.width = `${width}px`;
    visitor.style.height = `${height}px`;
    visitor.style.setProperty("--pet-zoom", String(petScale));
    const pace = visitorSpec.traits?.walk_speed ?? 1;
    visitor.style.setProperty("--stride", `${(0.5 / pace).toFixed(3)}s`);
    const wanted = `act-${guest.act} ${guest.facing} mood-happy ${visitorClasses}`.trim();
    if (visitor.className !== wanted) visitor.className = wanted;
    if (visitorFace.className !== "mood-happy") visitorFace.className = "mood-happy";
    visitor.style.transform = `translate(${guest.x - width / 2}px, ${guest.y - height}px)`;
    visitor.hidden = false;
  }

  // The line from the pet's hand to its hook, as far as it has flown.
  function drawRope(line) {
    // An svg element has no `hidden` property; the attribute does it.
    rope.toggleAttribute("hidden", !line);
    if (!line) return;
    // The grappling hook is whirled round the hand on a short line before
    // the throw (pet.css, egg-whirl), then flies as the rope's hook does.
    rope.classList.toggle("grappling", line.grapple);
    rope.classList.toggle("whirling", line.whirl > 0);
    const shot = line.whirl > 0 ? 0 : line.shot;
    const x = line.hand_x + (line.anchor_x - line.hand_x) * shot;
    const y = line.hand_y - line.whirl + (line.anchor_y - line.hand_y) * shot;
    if (line.grapple) {
      rope.querySelector(".whirl").style.transformOrigin = `${line.hand_x}px ${line.hand_y}px`;
      const turn = (Math.atan2(x - line.hand_x, line.hand_y - y) * 180) / Math.PI;
      const size = (petHeight / 104).toFixed(2);
      rope
        .querySelector(".grapple")
        .setAttribute("transform", `translate(${x},${y}) rotate(${turn.toFixed(1)}) scale(${size})`);
    }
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
    // Out of sight with the pet, such as under a full-screen window or a
    // screen saver. The class, unlike `hidden`, keeps the chat's scroll
    // place, so it comes back as it was.
    panel.classList.toggle("unseen", Boolean(view?.hidden));
    const showing = !panel.hidden && view && !view.hidden;
    if (!showing) {
      report(null);
      return;
    }
    sizePanel();
    panel.classList.toggle("below", Boolean(view.frame.below));
    const width = panel.offsetWidth;
    const height = panel.offsetHeight;
    const x = Math.max(0, Math.min(view.x - width / 2, window.innerWidth - width));
    const y = view.frame.below ? view.y + GAP : view.y - petHeight - GAP - height;
    panel.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
    report({ x: Math.round(x), y: Math.round(y), width, height });
  }

  // The open chat at the height the user chose, as far as the window has
  // room for it now. Rust grows the window to fit, and then it all shows.
  function sizePanel() {
    const sized = chatOpen && chatHeight !== null;
    panel.classList.toggle("sized", sized);
    if (!sized) return;
    const room = view.frame.below
      ? window.innerHeight - view.y - GAP - 4
      : view.y - petHeight - GAP - 4;
    const height = Math.max(CHAT_MIN, Math.min(chatHeight, room));
    panel.style.setProperty("--chat-height", `${Math.round(height)}px`);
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
    panel.hidden = vanished || !(chatOpen || speaking);
    // A card said out loud needs no words under it: they are in the chat.
    // One without words gets no empty bubble around it.
    const wordless = say.textContent.trim() === "";
    panel.classList.toggle("card-voiced", carded && (wordless || willSpeak(bot)));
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
    // A coding agent's question stays up until it is answered.
    question.restore();
  }

  const question = window.AlwaysBotQuestion.attach({
    card: cardView,
    input,
    addLine,
    call,
    hold: () => {
      cardView.hidden = false;
      carded = true;
      replyDone = false;
      showBubble();
    },
    write: () => {
      openChat();
      input.focus();
    },
  });

  // Whether replies are said out loud now.
  function willSpeak(face) {
    return Boolean(face?.voice?.voiced && !face.voice.muted && !face.text_only);
  }

  // ---- Chat

  // Whether the bot is answering, listening or speaking.
  const atWork = () => busy || stoppable || playing || Boolean(bot?.talking);

  // Puts the chat away after the minutes chosen in Settings, as its close
  // button does. Not while the bot is at work, something waits for the
  // user's answer, or the user has written something and not sent it.
  const autoHide = window.attachAutoHide({
    area: panel,
    isOpen: () => chatOpen,
    isNeeded: () =>
      atWork() ||
      speaking ||
      streaming !== null ||
      questions.size > 0 ||
      question.waiting() ||
      holdingItem !== null ||
      resize !== null ||
      input.value.trim() !== "",
    hide: closeChat,
  });

  function openChat() {
    if (chatOpen) return;
    if (view?.aloft) {
      // Rust hears of it now, so the pet starts no new stunt and a visitor
      // heads off; the chat itself shows once the pet has landed.
      if (!chatWaits) call("pet_chat", { open: true });
      chatWaits = true;
      return;
    }
    chatWaits = false;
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
    autoHide.touch();
    input.focus();
  }

  function closeChat() {
    if (chatWaits) {
      chatWaits = false;
      call("pet_chat", { open: false });
      return;
    }
    if (!chatOpen) return;
    chatOpen = false;
    call("pet_chat", { open: false });
    // A reply that ended while the chat was open goes now, not never.
    fadeBubble();
    showPanel();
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
    window.AlwaysBotStamp.trim(log, KEEP_LINES);
    logView.update();
    return item;
  }

  // Closes the box over the pet's head, at once and whatever is left to say.
  function closeCard() {
    clearTimeout(bubbleTimer);
    speaking = false;
    closed = true;
    // This may bring back a coding agent's open question.
    dropCard();
    showPanel();
  }

  // A click closes a card, but not a question or something caught: those
  // wait for an answer, and their buttons put them away.
  function cardCloses() {
    return !cardView.dataset.ask && choicesView.hidden;
  }

  function showBubble() {
    closed = false;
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
  cardView.addEventListener("pointerenter", () => {
    cardView.title = cardCloses() ? "Close" : "Open the chat";
  });
  cardView.addEventListener("click", (event) => {
    // A press on an answer that slipped off its button does nothing.
    if (event.target.closest?.(".answers")) return;
    if (cardCloses()) closeCard();
    else openChat();
  });
  say.addEventListener("click", () => {
    // Selecting text is not a click to open.
    if (String(window.getSelection())) return;
    openChat();
  });

  // What comes on the chat's channel and is no part of the conversation.
  const ASIDE = new Set(["timers", "now_playing", "noticed"]);

  function showChat(event) {
    if (!ASIDE.has(event.kind)) autoHide.touch();
    switch (event.kind) {
      case "you":
        streaming = null;
        closed = false;
        dropCard();
        say.textContent = "";
        sayView.jump();
        markSay();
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
        window.AlwaysBotMarkdown.render(say, text, openNote);
        logView.update();
        if (!closed) showBubble();
        sayView.update();
        markSay();
        break;
      }
      case "said":
        // Only said: the card that comes next has the same words.
        streaming = null;
        say.textContent = "";
        markSay();
        break;
      case "on_card":
        // The card that comes next says it: the line goes again.
        streaming?.remove();
        streaming = null;
        say.textContent = "";
        markSay();
        break;
      case "note":
        streaming = null;
        addLine("note", noteText(event.text));
        break;
      case "sheet":
        // A long answer went onto the Info Sheet: the bot holds up a page,
        // and the chat keeps a way back to it.
        streaming = null;
        addLine("sheet", sheetLine(event.title, event.canvas));
        holdCard({ icon: "note", big: event.canvas ? "Canvas" : "Info Sheet", small: event.title });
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
        askLine(event.id, event.text, event.offer);
        window.AlwaysBotCard.drawAsk(cardView, event, (allow, always) =>
          call("answer", { id: event.id, allow, always }),
        );
        cardView.hidden = false;
        carded = true;
        replyDone = false;
        showBubble();
        break;
      case "question":
        // A coding agent asks something: held up like a tool's question.
        streaming = null;
        say.textContent = "";
        question.show(event);
        break;
      case "asked":
        if (question.asked(event.id)) replyDone = true;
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
        question.again();
        break;
      case "answered":
        // Who answered and where it runs, under the reply.
        streaming = null;
        addLine(event.away ? "origin away" : "origin", event.by);
        break;
      case "noticed":
        // A desktop notification came: a twitch of the ears and a glance,
        // nothing more. What it said is not on the page.
        noticedUntil = Date.now() + 1200;
        clearTimeout(noticedTimer);
        noticedTimer = setTimeout(drawFace, 1250);
        drawFace();
        break;
      case "done":
        streaming = null;
        replyDone = true;
        closed = false;
        fadeBubble();
        break;
      case "timers":
        timers.set(event.timers);
        break;
      case "now_playing":
        showSong(event);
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

  // What the pet wears for how the bot is set: headphones while the user
  // turned the microphone off or a call muted it, a sleep mask while
  // do-not-disturb is on. Text-only chat is a way of talking, not a mute,
  // so it shows neither.
  function gearClasses(now) {
    let classes = "";
    if (now?.call || now?.voice?.muted) classes += " gear-phones";
    if (now?.dnd) classes += " gear-mask";
    return classes;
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
      playMove();
      const trick = view.trick ? ` trick-${view.trick}` : "";
      // Arms up while it holds a card over its head.
      const holding = (carded && speaking && !chatOpen) || catching ? " holding" : "";
      // Sweating, panting or wiping its brow while the computer works hard.
      const strain = view.strain ? ` strain-${view.strain}` : "";
      const noticed = Date.now() < noticedUntil ? " noticed" : "";
      // A touch command it just felt, and where one put it away.
      const touched = view.touch ? ` touch-${view.touch}` : "";
      const parked = view.parked ? ` parked-${view.parked}` : "";
      // Headphones while the microphone is off, a sleep mask during
      // do-not-disturb (character.js placeGear).
      const gear = gearClasses(bot);
      // Shivering while the room it was given to mind is cold.
      const cold = bot?.cold ? " shivering" : "";
      // The pack's look for listening, speaking or working, if it has one.
      // Not in its sleep, where nothing is going on.
      const state = view.act === "sleep" ? null : window.AlwaysBotCharacter.stateFor(bot?.mood, bot?.talking);
      // Swaying to music or watching a film (Rust says when), unless it is
      // busy with the user.
      const media = state ? null : view.media;
      const enjoys = media ? ` enjoys-${media}${view.media_moves ? " munching" : ""}` : "";
      const wantedPet =
        `act-${view.act} ${view.facing} mood-${mood}${trick}${holding}${strain}${noticed}${cold}${touched}${parked}${gear}${enjoys} ${packClasses}`.trim();
      if (pet.className !== wantedPet) pet.className = wantedPet;
      if (spec) window.AlwaysBotCharacter.showState(pet, face, spec, state);
      if (spec) window.AlwaysBotCharacter.enjoy(pet, spec, media, view.media_moves, view.facing === "left");
      // A helmet or the like for big stunts (habits.toml).
      if (spec) window.AlwaysBotCharacter.wearKit(pet, spec, view.kitted, view.facing === "left");
      // A pack's sleep scene (props.toml): into its locker or tent as it
      // falls asleep, back out as it wakes. Roaming keeps it still while
      // it comes out.
      if (spec) window.AlwaysBotCharacter.sleepScene(pet, spec, view.act === "sleep", view.facing === "left");
    }
    extra.textContent = EXTRAS[mood] ?? (bot?.cold ? "❄" : "");
  }

  // Starts or stops the character's own move as Rust says.
  function playMove() {
    const wanted = view.signature ? `${view.signature} ${view.take}` : "";
    if (wanted === playingMove) return;
    playingMove = wanted;
    if (!wanted || !spec) {
      window.AlwaysBotCharacter.stop(pet);
      return;
    }
    window.AlwaysBotCharacter.play(pet, spec, view.signature, view.facing === "left");
  }

  // The chosen character pack, read and checked in Rust.
  function useCharacter(next) {
    spec = next;
    playingMove = "";
    packClasses = window.AlwaysBotCharacter.build(pet, face, spec);
    hands = raisedHands(spec);
    petScale = spec.scale > 0 ? spec.scale : 1;
    petWidth = spec.width * petScale;
    petHeight = spec.height * petScale;
    // The pet size is laid out, not stretched: the pet's box takes the
    // size as drawn, and what is inside it is zoomed (pet.css), so the
    // browser draws every picture and edge afresh at that size. A scale()
    // transform instead blew up a picture drawn at the pack's own size,
    // which looked pixelated and smeared on a large pet.
    pet.style.width = `${petWidth}px`;
    pet.style.height = `${petHeight}px`;
    pet.style.setProperty("--pet-zoom", String(petScale));
    // A slow walker swings its legs slower to match.
    const pace = spec.traits?.walk_speed ?? 1;
    pet.style.setProperty("--stride", `${(0.5 / pace).toFixed(3)}s`);
    pet.className = "";
    if (view) place(view);
  }

  function showFace(next) {
    const worked = atWork();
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
      ? `· do not disturb (${next.dnd})${next.private ? " · private" : ""}`
      : [next.doing, next.call ? "muted for a call" : muted ? "mic off" : "", next.text_only ? "text only" : "", next.private ? "private" : ""]
          .filter(Boolean)
          .map((part) => `· ${part}`)
          .join(" ");
    talkButton.hidden = !next.voice;
    muteButton.hidden = !next.voice;
    muteButton.setAttribute("aria-pressed", String(muted));
    // A call mutes too, without touching this switch: the headphones show,
    // so the button says why.
    muteButton.title = muted
      ? "Microphone on"
      : next.call
        ? `Off for a call (${next.call}); click to keep it off afterward`
        : "Microphone off";
    if (next.voice) {
      talkButton.title = next.voice.wake_phrase
        ? `Talk now (or say "${next.voice.wake_phrase}")`
        : "Talk now (no wake word yet: teach it in Settings, Voice)";
    }
    dndButton.setAttribute("aria-pressed", String(Boolean(next.dnd)));
    busy = next.busy;
    if (!busy && sendAfter) sendHeld();
    stoppable = next.stoppable;
    stopButton.hidden = !stoppable;
    pet.title = stoppable ? "Click to stop" : "Click to talk, drag to carry";
    sendButton.textContent = busy ? "Stop" : "Send";
    // The minutes count from when the bot is done.
    if (worked || atWork()) autoHide.touch();
  }

  // ---- The mouse: a click opens the chat, a drag carries the pet.
  //
  // The page sees the pointer only within its own window, and the window
  // moves with the pet. Rust moves it a moment after it tells the page where
  // to, so the place the page heard of last is not always where the window
  // is yet; adding that place to the pointer made a carried pet jump about.
  // So while the pet is held its window covers the screen and stays put,
  // and a pointer position is turned into a screen position with whichever
  // of the window's recent places puts it nearest to where it was a moment
  // ago: the pointer moves a few pixels between events, and the window, as
  // it turns from the pet's box into the whole screen, far more.

  function onScreen(x, y, near) {
    if (!frames.length) return { x, y };
    if (!near) {
      // No earlier point to go by: where the window is now.
      const frame = windowNow();
      return { x: x + frame.left, y: y + frame.top };
    }
    // The pointer is on the screen, so a place that puts it far off the
    // screen is not where the window is, however near it is to the last.
    const right = Math.max(...frames.map((f) => f.left + f.width));
    const bottom = Math.max(...frames.map((f) => f.top + f.height));
    const offScreen = (p) => p.x < -64 || p.y < -64 || p.x > right + 64 || p.y > bottom + 64;
    let best = null;
    let bestDistance = Infinity;
    for (const frame of frames) {
      const point = { x: x + frame.left, y: y + frame.top };
      const distance =
        Math.hypot(point.x - near.x, point.y - near.y) + (offScreen(point) ? 1e6 : 0);
      if (distance <= bestDistance) {
        best = point;
        bestDistance = distance;
      }
    }
    return best;
  }

  let press = null;
  let hoverFrame = 0;
  let hoverTo = null;
  let carryFrame = 0;
  let carryTo = null;
  // ALWAYSBOT_PET_DEBUG=1 has the page say what it sees, on the terminal.
  let debug = false;
  const note = (text) => debug && call("pet_log", { text });
  invoke("pet_log", { text: null })
    .then((on) => (debug = Boolean(on)))
    .catch(() => {});
  const sizes = () =>
    frames.map((f) => `${f.width}x${f.height}@${f.left},${f.top}`).join(" ");

  // A carried pet is drawn where the pointer is in the window, by the
  // grip, whatever the page believes about where the window is: then it
  // cannot slip out of the hand, and it shows wherever the window does.
  function drawHeld() {
    if (!press?.moved || !press.client) return;
    const x = press.client.x - press.grip.x;
    const y = press.client.y - press.grip.y;
    drawAt(x, y);
  }

  // Draws the pet with its feet at x, y in the window.
  function drawAt(x, y) {
    pet.style.transform = `translate(${x - petWidth / 2}px, ${y - petHeight}px)`;
  }

  // Once the pet is picked up its window should grow to the screen. Where
  // it has not, soon after, Rust is told to carry it in its small window,
  // which follows it about, instead.
  let carriedSmall = false;

  function checkGrown() {
    if (!press?.moved || carriedSmall) return;
    const whole = frames.at(-1);
    const grown = whole && whole.width > 400 && sizeGap(whole) <= SIZE_SLACK;
    note(`check after pickup: window ${window.innerWidth}x${window.innerHeight}, frames ${sizes()}`);
    if (!grown) {
      carriedSmall = true;
      call("pet_hold_small", {
        detail: `asked ${whole ? `${whole.width}x${whole.height}` : "nothing"}, got ${window.innerWidth}x${window.innerHeight}`,
      });
    }
  }

  pet.addEventListener("mousedown", (event) => {
    if (event.button !== 0 || !view) return;
    event.preventDefault();
    const at = onScreen(event.clientX, event.clientY, null);
    press = {
      at,
      last: at,
      // When the button went down, for how long a click was.
      t: event.timeStamp,
      // Where on the pet it was taken hold of, from the middle of its feet,
      // as the page draws it: the pet stays under the pointer by this much.
      grip: { x: event.clientX - view.x, y: event.clientY - view.y },
      moved: false,
      // The pointer's latest places and times, for how fast it was going
      // when the user let go.
      trail: [],
    };
  });

  document.addEventListener("mousemove", (event) => {
    if (resize) {
      if ((event.buttons & 1) === 0) endResize(event);
      else resizeTo(event, true);
      return;
    }
    if (!press) {
      // Over the pet with no button down: Rust tells a stroke from a
      // pointer passing by.
      if (pet.contains(event.target)) {
        hoverTo = onScreen(event.clientX, event.clientY, null);
        if (!hoverFrame) {
          hoverFrame = requestAnimationFrame(() => {
            hoverFrame = 0;
            if (hoverTo) call("pet_hover", hoverTo);
            hoverTo = null;
          });
        }
      }
      return;
    }
    // The button came up where the page did not hear it.
    if (press.moved && (event.buttons & 1) === 0) {
      letGo(event);
      return;
    }
    const point = onScreen(event.clientX, event.clientY, press.last);
    press.last = point;
    press.client = { x: event.clientX, y: event.clientY };
    press.trail.push({ ...point, t: event.timeStamp });
    if (press.trail.length > 12) press.trail.shift();
    if (!press.moved) {
      if (Math.hypot(point.x - press.at.x, point.y - press.at.y) < 4) return;
      press.moved = true;
      note(`picked up at ${Math.round(point.x)},${Math.round(point.y)}, window ${window.innerWidth}x${window.innerHeight}, frames ${sizes()}`);
      call("pet_grab", { x: point.x, y: point.y, gripX: press.grip.x, gripY: press.grip.y });
      call("touch");
      // The chat folds away while the pet is carried and comes back, with
      // what was typed still there, once the pet is put down.
      chatAfterCarry = chatOpen || chatWaits;
      closeChat();
      setTimeout(checkGrown, 200);
    }
    drawHeld();
    carryTo = point;
    if (!carryFrame) {
      carryFrame = requestAnimationFrame(() => {
        carryFrame = 0;
        if (carryTo && press?.moved) call("pet_carry", carryTo);
      });
    }
  });

  // How fast the pointer was moving at the end, in pixels a second: over
  // its last tenth of a second or so, and nothing if it had stopped. Where
  // the window is carried small and jumps to keep up with the pet, a point
  // or two may be read against the wrong place of the window; a step faster
  // than any hand moves is such a misreading and is left out, so it cannot
  // fling the pet.
  const THROW_WINDOW_MS = 100;
  const STOPPED_MS = 60;
  const FASTEST_HAND = 8000;

  function speedAtEnd(trail, now) {
    const last = trail.at(-1);
    if (!last || now - last.t > STOPPED_MS) return { vx: 0, vy: 0 };
    let [dx, dy, ms] = [0, 0, 0];
    for (let i = 1; i < trail.length; i += 1) {
      const [from, to] = [trail[i - 1], trail[i]];
      const step = to.t - from.t;
      if (last.t - from.t > THROW_WINDOW_MS || step <= 0) continue;
      const moved = Math.hypot(to.x - from.x, to.y - from.y);
      if ((moved / step) * 1000 > FASTEST_HAND) continue;
      dx += to.x - from.x;
      dy += to.y - from.y;
      ms += step;
    }
    if (ms < 10) return { vx: 0, vy: 0 };
    return { vx: (dx / ms) * 1000, vy: (dy / ms) * 1000 };
  }

  // Carried hard into the side of the screen, the pointer stops there while
  // the hand still pushes, and no more moves come. Let go a moment later,
  // the pet is thrown into the side as fast as the pointer got there.
  const PRESS_MS = 400;
  const AT_THE_SIDE = 2;

  function pressedIntoSide(trail, now) {
    const last = trail.at(-1);
    const width = window.screen?.width ?? 0;
    if (!last || width <= 0 || now - last.t > PRESS_MS) return null;
    const sign = last.x <= AT_THE_SIDE ? -1 : last.x >= width - 1 - AT_THE_SIDE ? 1 : 0;
    if (!sign) return null;
    const speed = speedAtEnd(trail, last.t);
    return speed.vx * sign > 0 ? { ...speed, pressed: true } : null;
  }

  function letGo(event) {
    const moved = press.moved;
    const now = event?.timeStamp ?? performance.now();
    const speed = pressedIntoSide(press.trail, now) ?? speedAtEnd(press.trail, now);
    if (moved) note(`let go at ${Math.round(press.last.x)},${Math.round(press.last.y)}, window ${window.innerWidth}x${window.innerHeight}, speed ${Math.round(speed.vx)},${Math.round(speed.vy)}`);
    press = null;
    carryTo = null;
    if (moved) call("pet_drop", speed);
    return moved;
  }

  document.addEventListener("mouseup", (event) => {
    if (resize) {
      endResize(event);
      return;
    }
    if (!press) return;
    const held = event.timeStamp - press.t;
    if (letGo(event)) return;
    // Rust decides whether the click was a poke; the chat opens either way.
    if (!stoppable) call("pet_poke", { ms: held });
    if (stoppable && !chatOpen) {
      // A click while it talks stops it; the next click opens the chat.
      call("cancel");
    } else if (chatOpen || chatWaits) {
      // A second click while the chat waits for the landing calls it off.
      closeChat();
    } else {
      openChat();
    }
  });

  // ---- The chat's edge: drag it to make the chat taller or shorter, away
  // from the pet to grow it; double-click for the usual size.

  //
  // The window grows with the chat, a moment after it is told to, so the
  // pointer is measured on the screen, as for carrying the pet, rather than
  // against a window edge that may not be where it will be. While the edge
  // is dragged Rust makes the window as tall as the chat can get and keeps
  // it so; only the panel changes.

  grip.addEventListener("mousedown", (event) => {
    if (event.button !== 0 || !view) return;
    event.preventDefault();
    event.stopPropagation();
    const at = onScreen(event.clientX, event.clientY, null);
    resize = {
      below: Boolean(view.frame.below),
      height: panel.offsetHeight,
      // The tallest the chat may get before it would leave the screen.
      most: Math.max(CHAT_MIN, view.frame.chat_room),
      from: at.y,
      last: at,
      moved: false,
    };
    panel.classList.add("resizing");
    // Rust holds the window still from the first press.
    call("pet_chat_height", { height: chatHeight ?? resize.height, dragging: true });
  });

  function resizeTo(event, dragging) {
    const point = onScreen(event.clientX, event.clientY, resize.last);
    resize.last = point;
    // Away from the pet makes the chat taller.
    const moved = resize.below ? point.y - resize.from : resize.from - point.y;
    if (!resize.moved && Math.abs(moved) < 3) return;
    resize.moved = true;
    chatHeight = Math.round(Math.max(CHAT_MIN, Math.min(resize.most, resize.height + moved)));
    call("pet_chat_height", { height: chatHeight, dragging });
    placePanel();
  }

  function endResize(event) {
    if (resize.moved) {
      resizeTo(event, false);
    } else {
      // A press without a drag: let the window shrink back.
      call("pet_chat_height", { height: chatHeight, dragging: false });
    }
    resize = null;
    panel.classList.remove("resizing");
  }

  grip.addEventListener("dblclick", (event) => {
    event.preventDefault();
    chatHeight = null;
    call("pet_chat_height", { height: null, dragging: false });
    placePanel();
  });

  // ---- Controls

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

  talkButton.addEventListener("click", () => call("talk"));
  stopButton.addEventListener("click", () => call("cancel"));
  muteButton.addEventListener("click", () => call("toggle_mute"));
  dndButton.addEventListener("click", () => call("toggle_dnd"));
  document.getElementById("settings").addEventListener("click", () => call("open_settings"));
  document.getElementById("trust").addEventListener("click", () => call("open_trust", { view: "activity" }));
  document.getElementById("window").addEventListener("click", () => call("set_pet", { on: false }));
  document.getElementById("close").addEventListener("click", closeChat);

  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    if (question.stopReplying()) return;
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

  // The pet says it is ready only once these listen, or what Rust sends
  // first is lost.
  const listening = Promise.all([
    listen("character", (event) => useCharacter(event.payload)),
    listen("pet", (event) => place(event.payload)),
  ]).catch((error) => console.error("listen", error));
  // The window got to its new place and size: draw the pet for it.
  window.addEventListener("resize", () => {
    if (press?.moved && press.last) {
      // The pointer's place in the window changed with the window; until
      // the next move, work it out from the screen.
      const frame = windowNow();
      if (frame) press.client = { x: press.last.x - frame.left, y: press.last.y - frame.top };
      note(`window now ${window.innerWidth}x${window.innerHeight}`);
    }
    if (told) place(told);
  });
  listen("face", (event) => showFace(event.payload));
  listen("chat", (event) => showChat(event.payload));
  listen("open-chat", openChat);

  // Things this desktop does not let the app do, said once in the chat.
  invoke("startup_notes")
    .then((notes) => {
      for (const note of notes) addLine("note", noteText(note));
    })
    .catch((error) => console.error("startup_notes", error));

  invoke("pet_chat_height_saved")
    .then((height) => {
      chatHeight = height ?? null;
      placePanel();
    })
    .catch((error) => console.error("pet_chat_height_saved", error));

  listen("pet-chat-auto-hide", (event) => autoHide.set(event.payload));
  invoke("pet_chat_auto_hide")
    .then(autoHide.set)
    .catch((error) => console.error("pet_chat_auto_hide", error));

  invoke("character")
    .then(useCharacter)
    .catch((error) => console.error("character", error))
    .finally(async () => {
      call("refresh");
      await listening;
      // The pet may appear now, its look known.
      call("pet_ready", { still: stillMotion() });
    });
})();
