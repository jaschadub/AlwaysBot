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
  const content = document.getElementById("content");
  const grip = document.getElementById("grip");
  const status = document.getElementById("status");
  const pinButton = document.getElementById("pin");
  const copyButton = document.getElementById("copy");
  const saveButton = document.getElementById("save");
  const sourceButton = document.getElementById("source");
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
      window.AlwaysBotMarkdown.render(content, doc.text, askToOpen, { code: { copy: copyCode } });
      sheet.classList.toggle("writing", !doc.done);
      fit();
      if (atEnd && !doc.done) page.scrollTop = page.scrollHeight;
    });
  }

  // The window is as tall as the text needs, up to the size the user chose
  // (Rust keeps the bounds and the screen in mind). One request at a time;
  // the newest height wins.
  let fitting = false;
  let fitNext = 0;
  let fitted = 0;
  function fit() {
    const style = getComputedStyle(page);
    const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
    const around = window.innerHeight - page.clientHeight;
    const wanted = Math.ceil(around + content.offsetHeight + padding + 2);
    if (Math.abs(wanted - fitted) < 2) return;
    if (fitting) {
      fitNext = wanted;
      return;
    }
    fitting = true;
    fitted = wanted;
    call("sheet_fit", { height: wanted })
      .catch((error) => console.error("sheet_fit", error))
      .finally(() => {
        fitting = false;
        if (fitNext) {
          const next = fitNext;
          fitNext = 0;
          if (Math.abs(next - fitted) >= 2) {
            fitted = 0;
            fit();
          }
        }
      });
  }

  // The corner handle: the window's top left corner stays put while it is
  // resized, so the pointer's place in the page is the new size. Rust
  // clamps it, and remembers it once the button is let go.
  let resizing = null;
  grip.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    event.preventDefault();
    grip.setPointerCapture(event.pointerId);
    resizing = {
      dx: window.innerWidth - event.clientX,
      dy: window.innerHeight - event.clientY,
      busy: false,
      next: null,
    };
  });
  function sendSize(width, height, done) {
    const now = resizing;
    if (!now) return;
    if (now.busy && !done) {
      now.next = [width, height];
      return;
    }
    now.busy = true;
    call("sheet_resize", { width, height, done })
      .catch((error) => console.error("sheet_resize", error))
      .finally(() => {
        now.busy = false;
        if (now.next && resizing === now) {
          const [w, h] = now.next;
          now.next = null;
          sendSize(w, h, false);
        }
      });
  }
  grip.addEventListener("pointermove", (event) => {
    if (!resizing) return;
    sendSize(Math.round(event.clientX + resizing.dx), Math.round(event.clientY + resizing.dy), false);
  });
  const endResize = (event) => {
    if (!resizing) return;
    const width = Math.round(event.clientX + resizing.dx);
    const height = Math.round(event.clientY + resizing.dy);
    resizing.next = null;
    sendSize(width, height, true);
    resizing = null;
  };
  grip.addEventListener("pointerup", endResize);
  grip.addEventListener("pointercancel", endResize);
  grip.addEventListener("dblclick", () => {
    call("sheet_resize", { width: null, height: null, done: true })
      .then(() => {
        fitted = 0;
        fit();
      })
      .catch((error) => console.error("sheet_resize", error));
  });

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
    showSource(doc.source);
    document.title = `Info Sheet: ${doc.title}`;
    if (fresh) {
      page.scrollTop = 0;
      fitted = 0;
    }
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

  // What pinning does depends on the desktop: in front of other windows
  // (X11, Mac), in front and on every workspace (Hyprland, Sway), or
  // nothing at all (other Wayland desktops, where an app cannot ask to
  // stay in front), in which case the button is not shown.
  const PIN_WORDS = {
    top: ["Keep this sheet in front of your other windows", "Stop keeping this sheet in front"],
    workspaces: [
      "Keep this sheet in front and on every workspace",
      "Stop keeping this sheet in front and on every workspace",
    ],
  };
  let pinKind = "top";
  const pinTitle = () => (PIN_WORDS[pinKind] || PIN_WORDS.top)[pinned ? 1 : 0];
  call("sheet_pin_kind")
    .then((kind) => {
      pinKind = kind;
      pinButton.hidden = kind === "none";
      pinButton.title = pinTitle();
    })
    .catch((error) => console.error("sheet_pin_kind", error));
  pinButton.addEventListener("click", () => {
    const want = !pinned;
    call("sheet_pin", { on: want })
      .then(() => {
        pinned = want;
        pinButton.setAttribute("aria-pressed", String(pinned));
        pinButton.title = pinTitle();
        say(pinned ? (pinKind === "workspaces" ? "Pinned: in front, on every workspace." : "Pinned: in front.") : "Unpinned.");
      })
      .catch((error) => say(String(error), true));
  });

  // The web view's clipboard first; where it is kept from pages (some
  // WebKitGTK builds on Wayland), the system's own clipboard program
  // through Rust; last the old way of copying a selection.
  async function copy(text) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Not allowed here.
    }
    try {
      await call("copy_text", { text });
      return true;
    } catch (error) {
      console.error("copy_text", error);
    }
    try {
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
    } catch {
      return false;
    }
  }

  // A code block's Copy button: exactly the code, and a word on the button.
  async function copyCode(code, button) {
    const ok = await copy(code);
    button.textContent = ok ? "Copied" : "Could not copy";
    button.classList.toggle("copied", ok);
    button.classList.toggle("failed", !ok);
    if (!ok) say("Could not copy here; select the code instead.", true);
    setTimeout(() => {
      button.textContent = "Copy";
      button.classList.remove("copied", "failed");
    }, 1600);
  }
  copyButton.addEventListener("click", async () => {
    const text = `# ${doc.title}\n\n${doc.text.trim()}\n`;
    say((await copy(text)) ? "Copied." : "Could not copy here; select the text instead.", false);
  });

  // The page the sheet's content came from, as the tool that fetched it
  // declares it. Rust keeps the address and opens it; the page only asks.
  function showSource(source) {
    sourceButton.hidden = !source;
    if (!source) return;
    sourceButton.textContent = `Open in ${source.label}`;
    sourceButton.title = `Open ${source.url} in your default browser`;
  }
  sourceButton.addEventListener("click", () => {
    call("sheet_open_source").catch((error) => say(String(error), true));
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
