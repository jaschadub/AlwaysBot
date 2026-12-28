// A picture in an answer. Rust loads it and hands over a data: address, so
// the window itself never reaches the web. One from a site the user has not
// allowed is a button that names the site; a click on a picture opens it in
// the default image viewer.

(() => {
  "use strict";

  // Loaded pictures by address: an answer is drawn again with every
  // sentence, in the chat and in the bubble.
  const loaded = new Map();
  const MOST = 40;

  const invoke = (...given) => window.__TAURI__.core.invoke(...given);

  function load(source, agreed) {
    const known = loaded.get(source);
    if (known && !agreed) return known;
    const result = invoke("picture", { source, agreed });
    loaded.set(source, result);
    if (loaded.size > MOST) loaded.delete(loaded.keys().next().value);
    // After a failure the next drawing tries again.
    result.catch(() => loaded.delete(source));
    return result;
  }

  function button(className, label, act) {
    const node = document.createElement("button");
    node.type = "button";
    node.className = className;
    if (label) node.textContent = label;
    node.addEventListener("click", (event) => {
      // A picture in a bubble is not a click on the bubble.
      event.stopPropagation();
      act();
    });
    return node;
  }

  // The picture at `source`, filled in once it is there.
  function build(source, caption) {
    const root = document.createElement("span");
    root.className = "picture";
    const under = document.createElement("span");
    under.className = "picture-caption";
    under.textContent = caption;

    const say = (text) => {
      under.textContent = caption ? `${caption} (${text})` : text;
      root.replaceChildren(under);
    };
    const draw = (result) => {
      if (result.kind === "ask") {
        const label = `Show the picture from ${result.site}`;
        root.replaceChildren(button("picture-ask", label, () => fill(true)), under);
        return;
      }
      const img = document.createElement("img");
      img.alt = caption || "Picture";
      // The chat follows the end of an answer, also when it grows here.
      img.addEventListener("load", () => window.dispatchEvent(new Event("picture-drawn")));
      img.addEventListener("error", () => say("the picture cannot be shown"));
      img.src = result.data;
      const open = button("picture-open", "", () => {
        invoke("open_picture", { source }).catch((error) => say(String(error)));
      });
      open.title = "Open in your image viewer";
      open.append(img);
      root.replaceChildren(open, under);
    };
    const fill = (agreed) => load(source, agreed).then(draw, (error) => say(String(error)));

    root.append(under);
    fill(false);
    return root;
  }

  window.AlwaysBotPicture = { build, load };
})();
