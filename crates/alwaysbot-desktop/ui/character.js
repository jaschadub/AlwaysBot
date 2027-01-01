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

  // The corners a screen face is cut with (pet.css): those of the part it
  // fills, less the margin around it, in the face's own unscaled units.
  function screenCorners(spec, area) {
    const holder = spec.parts.find((p) => p.name === area.part);
    const match = /^(\d+(?:\.\d+)?)px$/.exec(holder?.radius ?? "");
    if (!match) return /^\d+(?:\.\d+)?%$/.test(holder?.radius ?? "") ? holder.radius : "";
    const radius = Math.max(0, Number(match[1]) - Math.min(area.x, area.y));
    const across = (radius * FACE_WIDTH) / area.width;
    const down = (radius * FACE_HEIGHT) / area.height;
    return `${across.toFixed(2)}px / ${down.toFixed(2)}px`;
  }

  // A prop (alwaysbot_core::props): a picture the character brings into
  // the scene, placed in the pet's box like a part. Hidden until one of its
  // scenes shows it.
  function makeProp(prop) {
    const element = document.createElement("div");
    element.className = "prop";
    element.dataset.prop = prop.name;
    const style = element.style;
    style.left = px(prop.x);
    style.top = px(prop.y);
    style.width = px(prop.width);
    style.height = px(prop.height);
    style.transformOrigin = `${prop.pivot[0]}px ${prop.pivot[1]}px`;
    const art = document.createElement("div");
    art.className = "art";
    art.style.backgroundImage = `url("${prop.image}")`;
    if (prop.flip) art.classList.add("flip");
    element.append(art);
    return element;
  }

  // The pack's props, in two layers of their own: one behind the body and
  // one in front of it. They sit beside the rig, not in it, so a scene can
  // move the character without its props, and they turn with the way the
  // pet faces as a whole (pet.css).
  function placeProps(pet, spec, rig) {
    pet.querySelectorAll(":scope > .props").forEach((layer) => layer.remove());
    const props = spec.props?.props ?? [];
    if (!props.length) return;
    const back = document.createElement("div");
    back.className = "props back";
    const front = document.createElement("div");
    front.className = "props front";
    for (const layer of [back, front]) layer.setAttribute("aria-hidden", "true");
    const made = new Map();
    for (const prop of props) {
      const element = makeProp(prop);
      made.set(prop.name, element);
      const parent = prop.parent ? made.get(prop.parent) : null;
      if (parent) parent.append(element);
      else (prop.layer === "back" ? back : front).append(element);
    }
    rig.before(back);
    rig.after(front);
  }

  // Puts the pack's body into `pet` (the #pet element), moving the existing
  // face element into the part that carries it.
  function build(pet, face, spec) {
    pet.querySelector(".rig")?.remove();
    delete pet.dataset.state;
    delete pet.dataset.sleepScene;
    delete pet.dataset.media;
    delete pet.dataset.mediaMoves;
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
    face.style.borderRadius = area.screen ? screenCorners(spec, area) : "";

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
    placeProps(pet, spec, rig);
    // After the body is in place: the fan goes into a hand.
    placeCues(pet, spec, holder);
    placeGear(spec, made);
    placeKit(pet, spec, made);
    // Classes for the pet element; the caller adds them to the ones it sets.
    const classes = [];
    if (!spec.mirror) classes.push("no-mirror");
    if (spec.sit === "crouch") classes.push("sit-crouch");
    if (!area.screen) classes.push("bare-face");
    if (area.eye_shape === "round") classes.push("round-eyes");
    if (area.glint) classes.push("glint");
    if (area.eyes) classes.push("fixed-eyes");
    if (area.pupils) classes.push("pupils");
    if (spec.habits?.open_eyes) classes.push("open-eyes");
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
  function placeCues(pet, spec, holder) {
    pet.querySelectorAll(".cue, :scope > .popcorn").forEach((cue) => cue.remove());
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
    // A bag of popcorn for films, unless the pack brings a snack of its
    // own (media.toml).
    if (spec.media?.popcorn !== false) pet.append(popcorn());
    placeEggs(pet, spec, holder);
  }

  // The bag with a few kernels that hop while it is munched (style.css).
  function popcorn() {
    const bag = document.createElement("div");
    bag.className = "popcorn";
    bag.setAttribute("aria-hidden", "true");
    for (let i = 0; i < 3; i++) bag.append(document.createElement("span"));
    return bag;
  }

  // The props AlwaysBot draws for the pet's surprises, the same for every
  // pack, so a character with small hands or none (the Orb) shows them as
  // well as the robot: stars circling its head while it is dizzy, the
  // smudge its head leaves on the glass when it knocks, and, while the
  // computer works hard, sweat drops, flushed cheeks, a paper fan and the
  // cloth it wipes its brow with afterward (pet.css shows them by act and
  // by strain-* class).
  //
  // Whatever sits on the face (stars, sweat, cheeks, cloth, a fan held up
  // without a hand) goes inside the part that carries the face, so it
  // moves with the head when the pet hops, walks, pants or plays a move.
  // That part gets its own --face-* values, measured in its own box. The
  // smudge stays outside: it is on the glass, not on the pet.
  function placeEggs(pet, spec, holder) {
    const add = (className, spans, into = holder) => {
      const element = document.createElement("div");
      element.className = `cue ${className}`;
      element.setAttribute("aria-hidden", "true");
      for (let i = 0; i < spans; i++) element.append(document.createElement("span"));
      into.append(element);
      return element;
    };
    const area = spec.face;
    holder.style.setProperty("--face-top", px(area.y));
    holder.style.setProperty("--face-left", px(area.x));
    holder.style.setProperty("--face-mid", px(area.y + area.height / 2));
    add("stars", 3);
    add("smudge", 2, pet);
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

  // ---- Gear: what the character wears so that anyone glancing at it can
  // tell how it is set. Headphones while the microphone is off (by the user
  // or for a call), a sleep mask while do-not-disturb is on. AlwaysBot draws
  // them for every pack, fitted to the part that carries the face, so a
  // store character wears them without knowing about them. pet.css and
  // style.css show them by the gear-phones and gear-mask classes.

  // The face is laid out at FACE_WIDTH by FACE_HEIGHT (style.css): the two
  // eyes, 40 by 56 with 34 between them, sit in a 64-high row above a 4-high
  // mouth, 12 apart, the whole centered. The mask covers this box of it.
  const MASK = { x: 30, y: 33, width: 148, height: 68 };
  const EYES_MIDDLE = 67;
  const SVG = "http://www.w3.org/2000/svg";

  function svgElement(name, attributes) {
    const element = document.createElementNS(SVG, name);
    for (const [key, value] of Object.entries(attributes)) element.setAttribute(key, String(value));
    return element;
  }

  const round = (value) => Math.round(value * 100) / 100;
  const clamp = (value, low, high) => Math.min(high, Math.max(low, value));

  // A layer the size of its host, in the host's own units, that may draw
  // past the host's edges.
  function layer(className, width, height) {
    const element = document.createElement("div");
    element.className = `gear ${className}`;
    element.setAttribute("aria-hidden", "true");
    const svg = svgElement("svg", {
      width: round(width),
      height: round(height),
      viewBox: `0 0 ${round(width)} ${round(height)}`,
    });
    element.append(svg);
    return { element, svg };
  }

  // Headphones on a box `width` by `height`, with the ear cups level with
  // `ears` (from the top), clamped to the box's middle half. The band peaks
  // `peak` above the box (a tenth of its height unless given).
  function headphones(width, height, ears, peak = Math.max(2, height * 0.1)) {
    const { element, svg } = layer("phones", width, height);
    const cupHeight = clamp(height * 0.46, 7, 70);
    const cupWidth = cupHeight * 0.52;
    const band = Math.max(1.6, height * 0.075);
    const middle = clamp(ears, height * 0.36, height * 0.64);
    const cupTop = middle - cupHeight / 2;
    const left = cupWidth * 0.12;
    const right = width - left;
    // The band peaks a little above the top of the box. A cubic with both
    // handles at the same height peaks a quarter of the way to them.
    const handle = (-peak - 0.25 * cupTop) / 0.75;
    const arc = `M${round(left)} ${round(cupTop + 1)} C${round(left)} ${round(handle)} ${round(right)} ${round(handle)} ${round(right)} ${round(cupTop + 1)}`;
    svg.append(
      svgElement("path", { d: arc, class: "band-edge", "stroke-width": round(band + 1.4) }),
      svgElement("path", { d: arc, class: "band", "stroke-width": round(band) }),
    );
    for (const x of [left, right]) {
      const cup = svgElement("rect", {
        class: "cup",
        x: round(x - cupWidth / 2),
        y: round(cupTop),
        width: round(cupWidth),
        height: round(cupHeight),
        rx: round(cupWidth * 0.45),
      });
      // The cushion on the side toward the head, in the accent color.
      const inward = x < width / 2 ? 1 : -1;
      const cushion = svgElement("rect", {
        class: "cushion",
        x: round(x - cupWidth * 0.18 + inward * cupWidth * 0.16),
        y: round(cupTop + cupHeight * 0.14),
        width: round(cupWidth * 0.36),
        height: round(cupHeight * 0.72),
        rx: round(cupWidth * 0.18),
      });
      // A red light: the microphone is off.
      const light = svgElement("circle", {
        class: "light-off",
        cx: round(x - inward * cupWidth * 0.12),
        cy: round(cupTop + cupHeight * 0.3),
        r: round(Math.max(0.9, cupWidth * 0.13)),
      });
      svg.append(cup, cushion, light);
    }
    return element;
  }

  // A sleep mask over the eyes of a face drawn in `area` (x, y, width,
  // height in the host's units), with a strap across the host, which is
  // `width` wide. While the bot is awake the mask sits pushed up on its
  // forehead (pet.css and style.css move it by --mask-up).
  function sleepMask(width, height, area) {
    const { element, svg } = layer("mask", width, height);
    const sx = area.width / FACE_WIDTH;
    const sy = area.height / FACE_HEIGHT;
    const top = area.y + MASK.y * sy;
    const tall = MASK.height * sy;
    const strap = Math.max(1.4, tall * 0.2);
    svg.append(
      svgElement("rect", {
        class: "strap",
        x: round(Math.min(area.x, 0) - 1),
        y: round(top + tall * 0.32 - strap / 2),
        width: round(Math.max(area.x + area.width, width) - Math.min(area.x, 0) + 2),
        height: round(strap),
        rx: round(strap / 2),
      }),
    );
    // The mask is drawn in a 148 by 68 box and fitted onto the face.
    const fit = svgElement("g", {
      transform: `translate(${round(area.x + MASK.x * sx)} ${round(top)}) scale(${round(sx)} ${round(sy)})`,
    });
    fit.append(
      svgElement("path", {
        class: "cover",
        d: "M4 18 Q4 3 22 3 Q48 3 62 8 Q74 12 86 8 Q100 3 126 3 Q144 3 144 18 L144 44 Q144 65 118 65 Q94 65 82 53 Q74 46 66 53 Q54 65 30 65 Q4 65 4 44 Z",
        "vector-effect": "non-scaling-stroke",
      }),
      svgElement("path", {
        class: "lashes",
        d: "M22 34 Q38 48 54 34 M94 34 Q110 48 126 34 M28 41 L24 47 M38 45 L38 51 M48 41 L52 47 M100 41 L96 47 M110 45 L110 51 M120 41 L124 47",
        "vector-effect": "non-scaling-stroke",
      }),
    );
    svg.append(fit);
    // Pushed up, its lower edge sits just above where the eyes start.
    element.style.setProperty("--mask-up", `${round(-(top + tall * 0.62 - area.y))}px`);
    return element;
  }

  // Puts the gear on a face: the headphones on `phones` (a host element
  // with its size, and optionally how far above it the band may reach), the
  // mask on `mask`, whose face is drawn in `area`.
  function wear(phones, mask, area) {
    for (const host of [phones.element, mask.element]) {
      host.querySelectorAll(":scope > .gear").forEach((gear) => gear.remove());
    }
    const ears = phones.areaTop + (area.y + EYES_MIDDLE * (area.height / FACE_HEIGHT));
    phones.element.append(headphones(phones.width, phones.height, ears, phones.peak));
    mask.element.append(sleepMask(mask.width, mask.height, area));
  }

  // The gear for a pack: the mask goes on the part with the face. The
  // headphones go on that part too, unless it is a screen or visor set in
  // a bigger part (the Orb's visor in its ball), which wears them instead.
  function placeGear(spec, made) {
    const part = (name) => spec.parts.find((p) => p.name === name);
    const holder = part(spec.face.part);
    if (!holder) return;
    let wearer = holder;
    if (holder.parent && holder.role !== "head") wearer = part(holder.parent) ?? holder;
    const offset = wearer === holder ? 0 : holder.y;
    wear(
      { element: made.get(wearer.name), width: wearer.width, height: wearer.height, areaTop: offset },
      { element: made.get(holder.name), width: holder.width, height: holder.height },
      spec.face,
    );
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

  // ---- Small signs of life for a bot at rest: a blink, a twitch of the
  // ears, a sway of the tail, a breath with its drifting Zz. Each plays
  // once and then nothing moves until the next, so in between the window
  // has nothing to draw. As endless CSS animations they kept the page
  // drawing 60 times a second all day, even while the eyes were simply
  // open. A beat is an attribute (`data-blink`) set for as long as its
  // animation lasts; the style sheets say what it looks like, and whether
  // it shows at all in a mood or an act.
  //
  // How long each lasts, and the shortest and longest rest before the
  // next, in milliseconds.
  const BEATS = {
    blink: { lasts: 300, rest: [2800, 5600] },
    breath: { lasts: 3100, rest: [2500, 4500] },
    ear: { lasts: 700, rest: [6000, 16000] },
    // Only seen in a cold room (the class `shivering`).
    shiver: { lasts: 1200, rest: [3000, 5000] },
    tail: { lasts: 3300, rest: [7000, 18000] },
  };

  // Keeps `element` going with the named beats, except while `unseen`.
  function live(element, names, unseen = () => false) {
    for (const name of names) {
      const { lasts, rest } = BEATS[name];
      const key = `data-${name}`;
      const later = () => setTimeout(play, rest[0] + Math.random() * (rest[1] - rest[0]));
      const play = () => {
        if (document.hidden || unseen()) return later();
        element.setAttribute(key, "");
        setTimeout(() => {
          element.removeAttribute(key);
          later();
        }, lasts);
      };
      later();
    }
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
  // in it) and the body as a whole are turned the other way by hand. An
  // idle scene with props plays the same way, its props showing meanwhile.
  function play(pet, spec, name, left) {
    stop(pet);
    const found = (spec.moves ?? []).find((m) => m.name === name);
    if (!found) {
      const scene = (spec.props?.scenes ?? []).find((s) => s.name === name && s.when === "idle");
      return scene ? playScene(pet, spec, scene, left) : [];
    }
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

  // Stops any move under way, and puts away the props of an idle scene.
  function stop(pet) {
    for (const animation of pet.getAnimations({ subtree: true })) {
      if (animation.id === "signature") animation.cancel();
    }
    showProps(pet, [], "on-move");
  }

  // ---- Scenes with props (alwaysbot_core::props). The poses are those of
  // moves, and may also name props. A prop shows only while one of its
  // scenes plays: `cls` says which kind shows it (on-move for an idle
  // scene, on-sleep for the sleep scene), so ending one never hides the
  // other's. A prop shown brings the props inside it along.
  const propNamed = (pet, name) =>
    [...pet.querySelectorAll(":scope > .props .prop")].find((e) => e.dataset.prop === name);

  function showProps(pet, names, cls) {
    for (const element of pet.querySelectorAll(`:scope > .props .prop.${cls}`)) {
      element.classList.remove(cls);
    }
    for (const name of names) {
      const element = propNamed(pet, name);
      if (!element) continue;
      element.classList.add(cls);
      for (const inner of element.querySelectorAll(".prop")) inner.classList.add(cls);
    }
  }

  // The props that come and go: those shown whose parent is not shown too.
  function outerProps(pet, names) {
    return names
      .map((name) => propNamed(pet, name))
      .filter((element) => element && !names.includes(element.parentElement?.dataset.prop));
  }

  // Animations for a scene's poses: the body and the pack's parts as in a
  // move, the props in their own layer, which pet.css already mirrors.
  function sceneAnimations(pet, spec, poses, left, timing) {
    const mirrored = left && spec.mirror;
    const running = [];
    const rig = pet.querySelector(".rig");
    if (rig && poses.some((pose) => pose.body)) {
      running.push(rig.animate(keyframes(poses, (pose) => pose.body, mirrored ? -1 : 1), timing));
    }
    const named = new Set(poses.flatMap((pose) => Object.keys(pose.parts ?? {})));
    for (const name of named) {
      const prop = propNamed(pet, name);
      const element = prop ?? partNamed(pet, name);
      if (!element) continue;
      const flip = !prop && mirrored && !element.closest(".body") ? -1 : 1;
      running.push(element.animate(keyframes(poses, (pose) => pose.parts?.[name], flip), timing));
    }
    return running;
  }

  // How long props take to fade in or out, as a share of `seconds`.
  function fadeShare(seconds) {
    return Math.min(0.2, 0.15 / Math.max(seconds, 0.3));
  }

  // An idle scene: the props show, fade in, play their part and fade out
  // again; the scene ends at rest, like a move.
  function playScene(pet, spec, scene, left) {
    const timing = { duration: scene.seconds * 1000, fill: "none" };
    showProps(pet, scene.props, "on-move");
    const running = sceneAnimations(pet, spec, scene.poses, left, timing);
    const fade = fadeShare(scene.seconds);
    for (const element of outerProps(pet, scene.props)) {
      running.push(
        element.animate(
          [
            { opacity: 0, offset: 0 },
            { opacity: 1, offset: fade },
            { opacity: 1, offset: 1 - fade },
            { opacity: 0, offset: 1 },
          ],
          timing,
        ),
      );
    }
    for (const animation of running) animation.id = "signature";
    // A move started meanwhile cancels these (stop), so a finish means the
    // scene ran to its end.
    running[0]?.addEventListener("finish", () => showProps(pet, [], "on-move"));
    return running;
  }

  // The sleep scene: while `asleep`, the props come in and the poses play
  // once and hold, then the scene's sleeping loop takes over the parts and
  // props it names; once awake, the
  // same animations run backward from wherever they are and the props go.
  // Returns the animations started, if any.
  function sleepScene(pet, spec, asleep, left) {
    const scene = (spec?.props?.scenes ?? []).find((s) => s.when === "sleep");
    if (!scene) return [];
    const now = pet.dataset.sleepScene ?? "";
    const ours = (id) => pet.getAnimations({ subtree: true }).filter((a) => a.id === id);
    if (asleep && now !== "in") {
      for (const animation of [...ours("sleep"), ...ours("sleep-loop")]) animation.cancel();
      stop(pet);
      pet.dataset.sleepScene = "in";
      showProps(pet, scene.props, "on-sleep");
      const timing = { duration: scene.seconds * 1000, fill: "both" };
      const running = sceneAnimations(pet, spec, scene.poses, left, timing);
      const fade = fadeShare(scene.seconds);
      for (const element of outerProps(pet, scene.props)) {
        running.push(
          element.animate(
            [
              { opacity: 0, offset: 0 },
              { opacity: 1, offset: fade },
              { opacity: 1, offset: 1 },
            ],
            timing,
          ),
        );
      }
      for (const animation of running) animation.id = "sleep";
      const loop = scene.sleeping;
      if (loop?.poses?.length) {
        Promise.all(running.map((a) => a.finished))
          .then(() => {
            if (pet.dataset.sleepScene !== "in") return;
            const looping = sceneAnimations(pet, spec, loop.poses, left, {
              duration: loop.seconds * 1000,
              iterations: Infinity,
            });
            for (const animation of looping) animation.id = "sleep-loop";
          })
          .catch(() => {});
      }
      return running;
    }
    if (!asleep && now === "in") {
      pet.dataset.sleepScene = "out";
      for (const animation of ours("sleep-loop")) animation.cancel();
      const running = ours("sleep");
      const rate = -(scene.seconds / Math.max(scene.wake_seconds || scene.seconds, 0.1));
      for (const animation of running) {
        animation.playbackRate = rate;
        animation.play();
      }
      Promise.all(running.map((a) => a.finished))
        .then(() => {
          if (pet.dataset.sleepScene !== "out") return;
          for (const animation of ours("sleep")) animation.cancel();
          showProps(pet, [], "on-sleep");
          delete pet.dataset.sleepScene;
        })
        .catch(() => {});
      if (!running.length) {
        showProps(pet, [], "on-sleep");
        delete pet.dataset.sleepScene;
      }
      return running;
    }
    return [];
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

  // ---- What it wears for big stunts (alwaysbot_core::habits), such as a
  // helmet: each thing sits in the part it is worn on, over the face, and
  // moves with it. Rust says when (`kitted`): from just before a stunt,
  // which waits while it puts the things on, until it is on its feet again.
  function placeKit(pet, spec, made) {
    delete pet.dataset.kit;
    for (const thing of spec.habits?.stunts?.wear ?? []) {
      const element = makeProp(thing);
      element.className = "worn";
      made.get(thing.part)?.append(element);
    }
    for (const name of spec.habits?.stunts?.hide ?? []) made.get(name)?.classList.add("put-away");
  }

  // Puts the things on or takes them off, as `on` says. The poses end at
  // rest with everything in place; taking off plays them backward.
  // Returns the animations started, if any.
  function wearKit(pet, spec, on, left) {
    const kit = spec?.habits?.stunts;
    const now = pet.dataset.kit ?? "";
    if (!kit || on === (now === "on")) return [];
    if (!on && now !== "on") return [];
    const ours = () => pet.getAnimations({ subtree: true }).filter((a) => a.id === "kit");
    for (const animation of ours()) animation.cancel();
    pet.dataset.kit = on ? "on" : "off";
    const done = () => {
      if (pet.dataset.kit === "off") delete pet.dataset.kit;
    };
    const mirrored = left && spec.mirror;
    const timing = { duration: kit.seconds * 1000, direction: on ? "normal" : "reverse" };
    const running = [];
    const rig = pet.querySelector(".rig");
    if (rig && kit.poses.some((pose) => pose.body)) {
      running.push(rig.animate(keyframes(kit.poses, (pose) => pose.body, mirrored ? -1 : 1), timing));
    }
    for (const name of new Set(kit.poses.flatMap((pose) => Object.keys(pose.parts ?? {})))) {
      const worn = [...pet.querySelectorAll(".worn")].find((e) => e.dataset.prop === name);
      const element = worn ?? partNamed(pet, name);
      if (!element) continue;
      const flip = mirrored && !element.closest(".body") ? -1 : 1;
      running.push(element.animate(keyframes(kit.poses, (pose) => pose.parts?.[name], flip), timing));
    }
    for (const animation of running) animation.id = "kit";
    if (!running.length) done();
    // One begun again meanwhile cancels these, and is not done yet.
    Promise.all(running.map((a) => a.finished)).then(done).catch(() => {});
    return running;
  }

  // ---- Music and films (alwaysbot_core::media_looks). `what` is "music",
  // "video" or null, and `moves` whether its loop plays now, both as Rust
  // says. The look's own props show for as long as `what` lasts; a loop
  // told to rest finishes the round it is in, so nothing snaps back.
  function enjoy(pet, spec, what, moves, left) {
    const look = what ? spec?.media?.looks?.[what] : null;
    const ours = () => pet.getAnimations({ subtree: true }).filter((a) => a.id === "media");
    if ((pet.dataset.media ?? "") !== (what ?? "")) {
      for (const animation of ours()) animation.cancel();
      pet.dataset.media = what ?? "";
      delete pet.dataset.mediaMoves;
      showProps(pet, look?.props ?? [], "on-media");
    }
    const wanted = Boolean(look?.poses?.length && moves);
    if (wanted === (pet.dataset.mediaMoves !== undefined)) return;
    if (wanted) {
      for (const animation of ours()) animation.cancel();
      pet.dataset.mediaMoves = "";
      // Added to where the parts are: a sitting pet's head and arms are
      // lowered (pet.css), and must stay so while it sways or munches.
      const timing = { duration: look.seconds * 1000, iterations: Infinity, composite: "add" };
      for (const animation of sceneAnimations(pet, spec, look.poses, left, timing)) animation.id = "media";
    } else {
      delete pet.dataset.mediaMoves;
      for (const animation of ours()) {
        const round = animation.effect.getComputedTiming().currentIteration ?? 0;
        animation.effect.updateTiming({ iterations: round + 1 });
      }
    }
  }

  window.AlwaysBotCharacter = { build, enjoy, live, moodFor, play, popcorn, sleepScene, stop, stateFor, showState, wear, wearKit };
})();
