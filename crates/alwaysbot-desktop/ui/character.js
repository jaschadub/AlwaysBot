// Builds the pet's body from a character pack. Rust reads and checks the
// pack (alwaysbot_core::character) and sends plain data: sizes, colours and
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
      // Colours were checked in Rust (#rgb or #rrggbb); pet.css picks the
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
    const rig = document.createElement("div");
    rig.className = "rig";
    const body = document.createElement("div");
    body.className = "body";
    rig.append(body);

    const made = new Map();
    for (const part of spec.parts) {
      const element = makePart(part);
      made.set(part.name, element);
      const parent = part.parent ? made.get(part.parent) : null;
      if (parent) parent.append(element);
      else if (UPRIGHT.has(part.role)) rig.append(element);
      else body.append(element);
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
    // The calm eye colour; moods set their own on the face and win.
    if (area.rest_eyes && !area.eyes) pet.style.setProperty("--eye", area.rest_eyes);
    else pet.style.removeProperty("--eye");
    if (area.mouth) pet.style.setProperty("--mouth", area.mouth);
    else pet.style.removeProperty("--mouth");
    pet.prepend(rig);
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
    return classes.join(" ");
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

  window.AlwaysBotCharacter = { build, moodFor };
})();
