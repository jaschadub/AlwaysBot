// Dropping things on the bot: a file, selected text or a link. The page
// reads only what was dropped, and only text: a file's name and contents
// (never its path or anything next to it), the text, or the address. Rust
// checks it again and the bot asks what to do with it before anything
// goes to a brain.

(() => {
  "use strict";

  // Files bigger than this are not read at all.
  const MAX_FILE_BYTES = 2 * 1024 * 1024;
  const NOT_TEXT = /^(image|audio|video|font)\//;
  const BINARY = /\.(png|jpe?g|gif|webp|bmp|ico|pdf|zip|gz|xz|zst|7z|rar|tar|deb|rpm|appimage|exe|dll|so|bin|iso|mp3|ogg|flac|wav|mp4|mkv|webm|mov|docx?|xlsx?|pptx?|odt|ods|odp|sqlite|db)$/i;

  function webAddress(text) {
    const line = (text || "").split(/\r?\n/).find((l) => l.trim() && !l.startsWith("#"));
    const url = line?.trim();
    return url && /^https?:\/\/\S+$/i.test(url) ? url : null;
  }

  // What was dropped, as { kind, name, text }, or a reason it cannot be.
  async function read(data) {
    const file = data.files && data.files[0];
    if (file) {
      if (NOT_TEXT.test(file.type) || BINARY.test(file.name)) {
        return { refused: `I can only read text files for now, not ${file.name}.` };
      }
      if (file.size > MAX_FILE_BYTES) {
        return { refused: `${file.name} is too big for me to read.` };
      }
      return { kind: "file", name: file.name, text: await file.text() };
    }
    const uris = data.getData("text/uri-list");
    const plain = data.getData("text/plain");
    if (/^file:/i.test((uris || "").trim())) {
      return { refused: "I could not read that file; try dropping it from the file manager." };
    }
    const link = webAddress(uris) || webAddress(plain);
    if (link && (!plain || plain.trim() === link || webAddress(plain) === link)) {
      return { kind: "link", text: link };
    }
    if (plain && plain.trim()) return { kind: "text", text: plain };
    return { refused: "There was nothing I could read in that." };
  }

  // Makes `target` take drops. `over(bool)` says when something is held
  // over it; `refused(text)` when a drop cannot be taken.
  function attach(target, { over, refused }) {
    let depth = 0;
    const accepts = (event) => {
      const types = Array.from(event.dataTransfer?.types || []);
      return types.includes("Files") || types.includes("text/plain") || types.includes("text/uri-list");
    };
    target.addEventListener("dragenter", (event) => {
      if (!accepts(event)) return;
      event.preventDefault();
      depth += 1;
      if (depth === 1) over(true);
    });
    target.addEventListener("dragover", (event) => {
      if (!accepts(event)) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "copy";
    });
    target.addEventListener("dragleave", () => {
      depth = Math.max(0, depth - 1);
      if (depth === 0) over(false);
    });
    target.addEventListener("drop", async (event) => {
      event.preventDefault();
      depth = 0;
      over(false);
      let item;
      try {
        item = await read(event.dataTransfer);
      } catch (error) {
        item = { refused: `I could not read that: ${error}` };
      }
      if (item.refused) {
        refused(item.refused);
        return;
      }
      window.__TAURI__.core
        .invoke("caught", { kind: item.kind, name: item.name ?? null, text: item.text })
        .catch((error) => refused(`I could not take that: ${error}`));
    });
    // Dropped next to the bot: the page must not open it instead.
    for (const kind of ["dragover", "drop"]) {
      document.addEventListener(kind, (event) => event.preventDefault());
    }
  }

  // The choices the bot offers for what it holds, as buttons.
  function choices(list, offered, { choose, ask, letGo }) {
    list.replaceChildren();
    for (const choice of offered) {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = choice.label;
      button.className = choice.id === "summarize" ? "first" : "";
      button.addEventListener("click", () => choose(choice.id));
      list.append(button);
    }
    const question = document.createElement("button");
    question.type = "button";
    question.textContent = "Ask about it";
    question.addEventListener("click", ask);
    const away = document.createElement("button");
    away.type = "button";
    away.className = "away";
    away.title = "Put it down";
    away.textContent = "✕";
    away.addEventListener("click", letGo);
    list.append(question, away);
  }

  // A short label for the card: at most 16 characters.
  function short(text) {
    return text.length <= 16 ? text : `${text.slice(0, 15)}…`;
  }

  window.AlwaysBotDrop = { attach, choices, short };
})();
