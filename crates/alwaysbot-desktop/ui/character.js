// Builds the pet's body from a character pack. Rust reads and checks the
// pack (alwaysbot_core::character) and sends plain data: sizes, colors and
// images as data: URLs. Nothing in a pack is ever run or parsed as markup;
// every value lands in a style property or a class name chosen here.

(() => {
  "use strict";

  // The face is drawn at this size (style.css) and scaled onto the pack's
  // face area.
  const FACE_WIDTH = 208;
  const FACE_HEIGHT = 150;

  // Parts that keep their way round when the pet turns: the face must not
  // be mirrored.
  const UPRIGHT = new Set(["head", "antenna"]);

  const px = (value) => `${value}px`;

  function makePart(part) {
    const element = document.createElement("div");
    element.className = `part ${part.role}`;
    if (part.side) element.classList.add(part.side);
    element.dataset.part = part.name;
    const style = element.style;
    style.left = px(part.x);
    style.top = px(part.y);
    style.width = px(part.width);
    style.height = px(part.height);
    style.transformOrigin = `${part.pivot[0]}px ${part.pivot[1]}px`;
    if (part.radius) style.borderRadius = part.radius;
    if (part.image) {
      element.classList.add("pictured");
      // Images are shown as pictures only: an SVG drawn this way cannot run
      // scripts or load anything.
      const art = document.createElement("div");
      art.className = "art";
      art.style.backgroundImage = `url("${part.image}")`;
      if (part.flip) art.classList.add("flip");
      element.append(art);
    }
    if (part.fill === "eye") {
      element.classList.add("eye-fill");
    } else if (part.fill) {
      // Colors were checked in Rust (#rgb or #rrggbb); pet.css picks the
      // one for the desktop's look.
      element.classList.add("filled");
      style.setProperty("--fill", part.fill);
      style.setProperty("--fill-light", part.fill_light ?? part.fill);
    }
    if (part.glow) element.classList.add("glow");
    if (part.shadow) element.classList.add("shadow");
    else if (part.edge) element.classList.add("edge");
    if (part.phase) style.setProperty("--phase", `${-part.phase}`);
    return element;
  }

  // Puts the pack's body into `pet` (the #pet element), moving the existing
  // face element into the part that carries it.
  function build(pet, face, spec) {
    pet.querySelector(".rig")?.remove();
    delete pet.dataset.state;
    face.style.removeProperty("--eye");
    const rig = document.createElement("div");
    rig.className = "rig";
    const body = document.createElement("div");
    body.className = "body";
    rig.append(body);

    // A character that floats drifts up and down in a wrapper of its own,
    // so nothing else that moves its parts or body has to know; parts
    // named as ground (a shadow) stay put outside it.
    const float = spec.states?.float;
    const ground = new Set(float?.ground ?? []);
    let floatBody = body;
    let floatRig = rig;
    if (float) {
      floatBody = document.createElement("div");
      floatBody.className = "float";
      floatRig = document.createElement("div");
      floatRig.className = "float";
      body.append(floatBody);
      rig.append(floatRig);
    }

    const made = new Map();
    for (const part of spec.parts) {
      const element = makePart(part);
      made.set(part.name, element);
      const parent = part.parent ? made.get(part.parent) : null;
      if (parent) parent.append(element);
      else if (ground.has(part.name)) {
        element.classList.add("ground");
        // Drawn first: the ground is behind everything that floats.
        body.insertBefore(element, floatBody === body ? null : floatBody);
      } else if (UPRIGHT.has(part.role)) floatRig.append(element);
      else floatBody.append(element);
    }

    const holder = made.get(spec.face.part);
    const area = spec.face;
    face.style.left = px(area.x);
    face.style.top = px(area.y);
    face.style.width = px(FACE_WIDTH);
    face.style.height = px(FACE_HEIGHT);
    face.style.transform = `scale(${area.width / FACE_WIDTH}, ${area.height / FACE_HEIGHT})`;
    holder.append(face);

    pet.style.width = px(spec.width);
    pet.style.height = px(spec.height);
    pet.dataset.character = spec.id;
    pet.style.setProperty("--crouch", px(spec.crouch ?? 8));
    if (area.eyes) pet.style.setProperty("--fixed-eye", area.eyes);
    else pet.style.removeProperty("--fixed-eye");
    // The calm eye color; moods set their own on the face and win.
    if (area.rest_eyes && !area.eyes) pet.style.setProperty("--eye", area.rest_eyes);
    else pet.style.removeProperty("--eye");
    if (area.mouth) pet.style.setProperty("--mouth", area.mouth);
    else pet.style.removeProperty("--mouth");
    if (float) {
      pet.style.setProperty("--float-bob", px(float.bob));
      pet.style.setProperty("--float-seconds", `${float.seconds}s`);
    } else {
      pet.style.removeProperty("--float-bob");
      pet.style.removeProperty("--float-seconds");
    }
    pet.prepend(rig);
    // After the body is in place: the fan goes into a hand.
    placeCues(pet, spec);
    // Classes for the pet element; the caller adds them to the ones it sets.
    const classes = [];
    if (!spec.mirror) classes.push("no-mirror");
    if (spec.sit === "crouch") classes.push("sit-crouch");
    if (!area.screen) classes.push("bare-face");
    if (area.eye_shape === "round") classes.push("round-eyes");
    if (area.glint) classes.push("glint");
    if (area.eyes) classes.push("fixed-eyes");
    if (area.pupils) classes.push("pupils");
    if (area.mouth) classes.push("own-mouth");
    if (area.mouth_shape === "cat") classes.push("cat-mouth");
    if (float) classes.push("floats");
    return classes.join(" ");
  }

  // The signs AlwaysBot draws beside every character, whatever the pack:
  // sound arcs coming in at both sides of its face while it listens, and
  // three dots by its head while it works on an answer (pet.css shows them
  // by mood). They sit just outside the pet's box, at the face's height,
  // so they never cover the drawing.
  function placeCues(pet, spec) {
    pet.querySelectorAll(".cue").forEach((cue) => cue.remove());
    // Where the face is in the pet's box: its part's place plus every
    // parent's.
    let top = spec.face.y;
    let left = spec.face.x;
    let name = spec.face.part;
    while (name) {
      const part = spec.parts.find((p) => p.name === name);
      if (!part) break;
      top += part.y;
      left += part.x;
      name = part.parent;
    }
    pet.style.setProperty("--face-mid", px(top + spec.face.height / 2));
    pet.style.setProperty("--face-top", px(top));
    pet.style.setProperty("--face-left", px(left));
    pet.style.setProperty("--face-width", px(spec.face.width));
    pet.style.setProperty("--face-height", px(spec.face.height));
    for (const side of ["left", "right"]) {
      const hear = document.createElement("div");
      hear.className = `cue hear ${side}`;
      hear.setAttribute("aria-hidden", "true");
      for (let i = 0; i < 3; i++) hear.append(document.createElement("span"));
      pet.append(hear);
    }
    const busy = document.createElement("div");
    busy.className = "cue busy";
    busy.setAttribute("aria-hidden", "true");
    for (let i = 0; i < 3; i++) busy.append(document.createElement("span"));
    pet.append(busy);
    placeEggs(pet);
  }

  // The props AlwaysBot draws for the pet's surprises, the same for every
  // pack, so a character with small hands or none (the Orb) shows them as
  // well as the robot: stars circling its head while it is dizzy, the
  // smudge its head leaves on the glass when it knocks, and, while the
  // computer works hard, sweat drops, flushed cheeks, a paper fan and the
  // cloth it wipes its brow with afterward (pet.css shows them by act and
  // by strain-* class).
  function placeEggs(pet) {
    const add = (className, spans) => {
      const element = document.createElement("div");
      element.className = `cue ${className}`;
      element.setAttribute("aria-hidden", "true");
      for (let i = 0; i < spans; i++) element.append(document.createElement("span"));
      pet.append(element);
      return element;
    };
    add("stars", 3);
    add("smudge", 2);
    add("sweat left", 2);
    add("sweat right", 2);
    add("blush", 2);
    const fan = add("fan", 0);
    const leaf = document.createElement("span");
    leaf.className = "leaf";
    const stick = document.createElement("span");
    stick.className = "stick";
    fan.append(leaf, stick);
    add("cloth", 1);
    // A pack with arms holds the fan in the hand of its left arm, which
    // fans it; one without (the Orb, a crab's claws) has it waving by its
    // face on its own.
    const arm =
      pet.querySelector(".rig .part.arm.left") ?? pet.querySelector(".rig .part.arm");
    if (arm) {
      arm.classList.add("holds-fan");
      fan.classList.add("in-hand");
      arm.append(fan);
    }
  }

  // Acts where the pet is up and moving about. A bot that has been left alone
  // for a while turns sleepy, but a pet strolling along the desktop should
  // not do it with drooping eyelids: it looks awake while it walks or climbs,
  // and only shows the sleepy face once it stops. Falling asleep (do not
  // disturb, or a long time alone) stops the walk first, so closed eyes still
  // show where they belong.
  const AWAKE_ACTS = new Set(["walk", "climb", "run", "shoot"]);
  const DROWSY = new Set(["sleepy", "asleep"]);

  // The mood the pet shows for an act, given the bot's own mood.
  function moodFor(act, mood) {
    return AWAKE_ACTS.has(act) && DROWSY.has(mood) ? "neutral" : mood;
  }

  // What the bot is doing, as far as the body shows it: speaking while the
  // mouth moves, listening, or working on an answer (thinking, tools).
  // Null otherwise.
  function stateFor(mood, talking) {
    if (talking) return "speaking";
    if (mood === "listening") return "listening";
    if (mood === "thinking") return "working";
    return null;
  }

  // ---- Signature moves. A move is a list of poses (alwaysbot_core::moves,
  // checked in Rust: plain numbers inside fixed limits). Each pose turns,
  // shifts and stretches the whole body and some parts; a part a pose
  // leaves out is at rest in it, and every move starts and ends at rest.
  // The page plays it with the Web Animations API on the separate
  // translate, rotate and scale properties, so it adds to the pose a part
  // already has and leaves the part's own transform alone.

  const EASE = {
    "in-out": "ease-in-out",
    in: "ease-in",
    out: "ease-out",
    linear: "linear",
    // Holds the pose before, then jumps at the new pose's time.
    snap: "steps(1, end)",
  };
  const REST = { turn: 0, move: [0, 0], scale: [1, 1] };

  const number = (value, fallback) => (Number.isFinite(value) ? value : fallback);

  function frame(shift, flip, offset) {
    const turn = number(shift.turn, 0) * flip;
    const [x, y] = shift.move ?? REST.move;
    const [wide, tall] = shift.scale ?? REST.scale;
    return {
      offset,
      translate: `${number(x, 0) * flip}px ${number(y, 0)}px`,
      rotate: `${turn}deg`,
      scale: `${number(wide, 1)} ${number(tall, 1)}`,
    };
  }

  // Keyframes for one target: `pick` finds its shift in a pose.
  function keyframes(poses, pick, flip) {
    const frames = [];
    if (!poses.length || poses[0].at > 0) frames.push(frame(REST, flip, 0));
    for (const pose of poses) {
      // A pose's ease says how it is reached: it belongs on the frame before.
      if (frames.length) frames[frames.length - 1].easing = EASE[pose.ease] ?? "ease-in-out";
      frames.push(frame(pick(pose) ?? REST, flip, Math.min(1, Math.max(0, pose.at))));
    }
    if (frames[frames.length - 1].offset < 1) {
      frames[frames.length - 1].easing = "ease-in-out";
      frames.push(frame(REST, flip, 1));
    }
    return frames;
  }

  // Plays the move called `name` on the pet built from `spec`; `left` says
  // the pet faces left. Returns the animations, or none when the pack has
  // no such move. Parts outside the mirrored body (the head and what sits
  // in it) and the body as a whole are turned the other way by hand.
  function play(pet, spec, name, left) {
    stop(pet);
    const found = (spec.moves ?? []).find((m) => m.name === name);
    if (!found) return [];
    const mirrored = left && spec.mirror;
    const timing = { duration: found.seconds * 1000, fill: "none" };
    const running = [];
    const rig = pet.querySelector(".rig");
    if (rig && found.poses.some((pose) => pose.body)) {
      const frames = keyframes(found.poses, (pose) => pose.body, mirrored ? -1 : 1);
      running.push(rig.animate(frames, timing));
    }
    const named = new Set(found.poses.flatMap((pose) => Object.keys(pose.parts ?? {})));
    for (const part of named) {
      const element = [...pet.querySelectorAll(".part")].find((e) => e.dataset.part === part);
      if (!element) continue;
      const flip = mirrored && !element.closest(".body") ? -1 : 1;
      const frames = keyframes(found.poses, (pose) => pose.parts?.[part], flip);
      running.push(element.animate(frames, timing));
    }
    for (const animation of running) animation.id = "signature";
    return running;
  }

  // Stops any move under way.
  function stop(pet) {
    for (const animation of pet.getAnimations({ subtree: true })) {
      if (animation.id === "signature") animation.cancel();
    }
  }

  const partNamed = (pet, name) =>
    [...pet.querySelectorAll(".part")].find((e) => e.dataset.part === name);

  // Animations for a list of poses on the pet: the body (on .rig) and each
  // part a pose names. `timing` says how they run.
  function animatePoses(pet, poses, flip, timing, id) {
    const running = [];
    const rig = pet.querySelector(".rig");
    if (rig && poses.some((pose) => pose.body)) {
      running.push(rig.animate(keyframes(poses, (pose) => pose.body, flip), timing));
    }
    const named = new Set(poses.flatMap((pose) => Object.keys(pose.parts ?? {})));
    for (const part of named) {
      const element = partNamed(pet, part);
      if (!element) continue;
      running.push(element.animate(keyframes(poses, (pose) => pose.parts?.[part], 1), timing));
    }
    for (const animation of running) animation.id = id;
    return running;
  }

  // ---- State looks (alwaysbot_core::states): while the bot listens,
  // speaks or works, a pack may loop poses, swap some of its colors and
  // color the eyes. `state` is what stateFor says, or null to go back to
  // rest. Returns the loop's animations.
  function showState(pet, face, spec, state) {
    const wanted = state && spec?.states?.looks?.[state] ? state : "";
    if ((pet.dataset.state ?? "") === wanted) return [];
    pet.dataset.state = wanted;
    for (const animation of pet.getAnimations({ subtree: true })) {
      if (animation.id === "state") animation.cancel();
    }
    // Back to the pack's own colors and eyes.
    for (const element of pet.querySelectorAll(".part[data-state-fill]")) {
      const part = spec.parts.find((p) => p.name === element.dataset.part);
      element.style.setProperty("--fill", part?.fill ?? "");
      element.style.setProperty("--fill-light", part?.fill_light ?? part?.fill ?? "");
      delete element.dataset.stateFill;
    }
    face.style.removeProperty("--eye");
    if (spec?.face?.rest_eyes && !spec.face.eyes) pet.style.setProperty("--eye", spec.face.rest_eyes);
    else pet.style.removeProperty("--eye");
    if (!wanted) return [];
    const look = spec.states.looks[wanted];
    for (const { part, fill } of look.colors ?? []) {
      const element = partNamed(pet, part);
      if (!element) continue;
      element.dataset.stateFill = "1";
      element.style.setProperty("--fill", fill);
      element.style.setProperty("--fill-light", fill);
    }
    if (look.eyes) {
      face.style.setProperty("--eye", look.eyes);
      pet.style.setProperty("--eye", look.eyes);
    }
    if (!look.poses?.length) return [];
    const timing = { duration: look.seconds * 1000, iterations: Infinity };
    return animatePoses(pet, look.poses, 1, timing, "state");
  }

  window.AlwaysBotCharacter = { build, moodFor, play, stop, stateFor, showState };
})();
