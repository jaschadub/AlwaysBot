// Dropping things on the bot: a file, selected text or a link. Only what
// was dropped is read, and only as text: a file's name and contents, the
// text, or the address. PDFs, and files a desktop hands over only by
// address, are read by Rust (that one file, never anything next to it). Rust
// checks it again and the bot asks what to do with it before anything
// goes to a brain.

(() => {
  "use strict";

  // Text files bigger than this are not read at all; PDFs may be bigger,
  // since most of a PDF is not its words.
  const MAX_FILE_BYTES = 2 * 1024 * 1024;
  const MAX_PDF_BYTES = 25 * 1024 * 1024;
  const NOT_TEXT = /^(image|audio|video|font)\//;
  const BINARY = /\.(png|jpe?g|gif|webp|bmp|ico|zip|gz|xz|zst|7z|rar|tar|deb|rpm|appimage|exe|dll|so|bin|iso|mp3|ogg|flac|wav|mp4|mkv|webm|mov|docx?|xlsx?|pptx?|odt|ods|odp|sqlite|db)$/i;
  const PDF = /\.pdf$/i;

  function webAddress(text) {
    const line = (text || "").split(/\r?\n/).find((l) => l.trim() && !l.startsWith("#"));
    const url = line?.trim();
    return url && /^https?:\/\/\S+$/i.test(url) ? url : null;
  }

  function fileAddress(text) {
    const line = (text || "").split(/\r?\n/).find((l) => l.trim() && !l.startsWith("#"));
    const url = line?.trim();
    return url && /^file:\/\/\S+$/i.test(url) ? url : null;
  }

  // A path as a file:// address, each part encoded.
  function fileUri(path) {
    return `file://${path.split("/").map(encodeURIComponent).join("/")}`;
  }

  // The dropped file, from the file list or, where a desktop only fills
  // the item list, from there.
  function droppedFile(data) {
    if (data.files && data.files[0]) return data.files[0];
    for (const item of Array.from(data.items || [])) {
      if (item.kind === "file") {
        const file = item.getAsFile();
        if (file) return file;
      }
    }
    return null;
  }

  // What was dropped, as { kind, name, text }, a PDF as { kind: "bytes",
  // name, bytes }, a file only known by address as { kind: "path", uri },
  // or a reason it cannot be taken.
  async function read(data) {
    const file = droppedFile(data);
    if (file) {
      if (file.type === "application/pdf" || PDF.test(file.name)) {
        if (file.size > MAX_PDF_BYTES) return { refused: `${file.name} is too big for me to read.` };
        return { kind: "bytes", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) };
      }
      if (NOT_TEXT.test(file.type) || BINARY.test(file.name)) {
        return { refused: `I can only read text files and PDFs with text in them for now, not ${file.name}.` };
      }
      if (file.size > MAX_FILE_BYTES) {
        return { refused: `${file.name} is too big for me to read.` };
      }
      return { kind: "file", name: file.name, text: await file.text() };
    }
    const uris = data.getData("text/uri-list");
    const plain = data.getData("text/plain");
    // Some file managers hand over only the file's address; Rust reads
    // that one file.
    const path = fileAddress(uris) || fileAddress(plain);
    if (path) return { kind: "path", uri: path };
    const link = webAddress(uris) || webAddress(plain);
    if (link && (!plain || plain.trim() === link || webAddress(plain) === link)) {
      return { kind: "link", text: link };
    }
    if (plain && plain.trim()) return { kind: "text", text: plain };
    const types = Array.from(data.types || []).join(", ") || "nothing";
    console.warn("drop with nothing readable; types:", types);
    return { refused: `There was nothing I could read in that (it came as ${types}).` };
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
      const { invoke } = window.__TAURI__.core;
      let taking;
      if (item.kind === "bytes") {
        taking = invoke("caught_bytes", item.bytes, {
          headers: { "x-file-name": encodeURIComponent(item.name) },
        });
      } else if (item.kind === "path") {
        taking = invoke("caught_path", { uri: item.uri });
      } else {
        taking = invoke("caught", { kind: item.kind, name: item.name ?? null, text: item.text });
      }
      taking.catch((error) => refused(String(error)));
    });
    // Files, and links dragged from a browser, may come as the window's
    // own drop event instead, as paths; GTK desktops hand them over that
    // way. Text still comes to the page.
    const here = window.__TAURI__.webviewWindow?.getCurrentWebviewWindow?.();
    here?.onDragDropEvent((event) => {
      const { type, paths } = event.payload || {};
      if (type === "enter") over(true);
      if (type === "leave") over(false);
      if (type !== "drop") return;
      over(false);
      const path = paths?.[0];
      if (!path) {
        refused("There was nothing I could read in that.");
        return;
      }
      const { invoke } = window.__TAURI__.core;
      const taking = /^https?:\/\//i.test(path)
        ? invoke("caught", { kind: "link", name: null, text: path })
        : invoke("caught_path", { uri: fileUri(path) });
      taking.catch((error) => refused(String(error)));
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
