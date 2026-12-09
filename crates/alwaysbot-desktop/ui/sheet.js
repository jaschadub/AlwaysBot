// The Info Sheet's page: a long answer drawn as formatted text on a sheet
// of paper that unrolls when it opens and rolls up when it is dismissed.
// The text arrives from Rust as it streams; markdown.js draws it, never as
// markup.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const sheet = document.getElementById("sheet");
  const title = document.getElementById("title");
  const page = document.getElementById("page");
  const status = document.getElementById("status");
  const pinButton = document.getElementById("pin");
  const copyButton = document.getElementById("copy");
  const saveButton = document.getElementById("save");
  const ask = document.getElementById("ask");
  const askUrl = document.getElementById("ask-url");

  const ROLL_MS = 420;
  let doc = { title: "Info Sheet", text: "", done: false, number: 0 };
  let drawing = 0;
  let statusTimer = 0;
  let pinned = false;
  let asking = null;

  const call = (command, args) => invoke(command, args);

  function say(text, trouble = false) {
    clearTimeout(statusTimer);
    status.textContent = text;
    status.classList.toggle("trouble", trouble);
    status.hidden = false;
    statusTimer = setTimeout(() => (status.hidden = true), 5000);
  }

  // Redraws at most once a frame while the text streams in.
  function draw() {
    if (drawing) return;
    drawing = requestAnimationFrame(() => {
      drawing = 0;
      // Follow the end while the reader is there.
      const atEnd = page.scrollHeight - page.scrollTop - page.clientHeight < 24;
      window.AlwaysBotMarkdown.render(page, doc.text, askToOpen);
      if (atEnd && !doc.done) page.scrollTop = page.scrollHeight;
      sheet.classList.toggle("writing", !doc.done);
    });
  }

  let unrolled = 0;
  function unroll() {
    clearTimeout(unrolled);
    sheet.classList.remove("rolling-up");
    sheet.classList.add("rolled");
    void sheet.offsetWidth;
    sheet.classList.remove("rolled");
    // Some web views do not redraw a clip that changes while the window is
    // being mapped; after the roll the sheet is shown whole regardless.
    sheet.classList.remove("open");
    unrolled = setTimeout(() => sheet.classList.add("open"), ROLL_MS + 80);
  }

  // A sheet opened again (from the chat, or a window shown again) unrolls
  // too, not only a new one.
  function use(next) {
    const fresh = next.number !== doc.number;
    doc = { ...next };
    title.textContent = doc.title;
    document.title = `Info Sheet: ${doc.title}`;
    if (fresh) page.scrollTop = 0;
    if (doc.number > 0 && (fresh || sheet.classList.contains("rolled"))) unroll();
    draw();
  }

  // Shown again by the desktop: fetch the sheet and open it.
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "visible") return;
    call("sheet_now")
      .then(use)
      .catch((error) => console.error("sheet_now", error));
  });

  function rollUp() {
    clearTimeout(unrolled);
    sheet.classList.remove("open");
    sheet.classList.add("rolling-up");
    setTimeout(() => {
      call("sheet_close").catch((error) => console.error("sheet_close", error));
      sheet.classList.remove("rolling-up");
      sheet.classList.add("rolled");
    }, ROLL_MS);
  }

  // A link opens only after a yes here, and only a web address.
  function askToOpen(url) {
    if (!/^https?:\/\//i.test(url)) {
      say("Only web addresses open from the sheet.", true);
      return;
    }
    asking = url;
    askUrl.textContent = url;
    ask.hidden = false;
    document.getElementById("ask-no").focus();
  }
  document.getElementById("ask-yes").addEventListener("click", () => {
    const url = asking;
    asking = null;
    ask.hidden = true;
    if (url) call("sheet_open_link", { url }).catch((error) => say(String(error), true));
  });
  document.getElementById("ask-no").addEventListener("click", () => {
    asking = null;
    ask.hidden = true;
  });

  pinButton.addEventListener("click", () => {
    pinned = !pinned;
    pinButton.setAttribute("aria-pressed", String(pinned));
    pinButton.title = pinned ? "Stop keeping on top" : "Keep on top";
    call("sheet_pin", { on: pinned }).catch((error) => console.error("sheet_pin", error));
  });

  async function copy(text) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Some web views keep the clipboard API to themselves.
      const area = document.createElement("textarea");
      area.value = text;
      area.setAttribute("readonly", "");
      area.style.position = "fixed";
      area.style.opacity = "0";
      document.body.append(area);
      area.select();
      const done = document.execCommand("copy");
      area.remove();
      return done;
    }
  }
  copyButton.addEventListener("click", async () => {
    const text = `# ${doc.title}\n\n${doc.text.trim()}\n`;
    say((await copy(text)) ? "Copied." : "Could not copy here; select the text instead.", false);
  });

  saveButton.addEventListener("click", () => {
    call("sheet_save")
      .then((path) => say(`Saved to ${path}`))
      .catch((error) => say(String(error), true));
  });

  document.getElementById("close").addEventListener("click", rollUp);
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    if (!ask.hidden) {
      ask.hidden = true;
      asking = null;
    } else {
      rollUp();
    }
  });

  listen("sheet", (event) => use(event.payload));
  listen("sheet-text", (event) => {
    const [number, text] = event.payload;
    if (number !== doc.number) return;
    doc.text += text;
    draw();
  });

  call("sheet_now")
    .then(use)
    .catch((error) => console.error("sheet_now", error));
})();
