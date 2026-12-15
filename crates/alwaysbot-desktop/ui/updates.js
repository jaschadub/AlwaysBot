// The settings window's Updates part and the pet's monitor list. What is
// out, a look on demand, and "Download and verify"; the checking and the
// download happen in Rust, and nothing is installed from here.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const byId = (id) => document.getElementById(id);

  const status = byId("update_status");
  const look = byId("update_look");
  const download = byId("update_download");
  const notes = byId("update_notes");
  const result = byId("update_result");
  const command = byId("update_command");
  let page = null;

  function show(state) {
    page = state.page;
    const checked = state.last_check ? `Last looked ${state.last_check}.` : "Not looked yet.";
    if (state.waiting) {
      status.textContent = `Version ${state.waiting} is out (you have ${state.current}). ${checked}`;
    } else {
      status.textContent = `You have ${state.current}, the newest seen. ${checked}`;
    }
    download.hidden = !state.waiting;
    download.textContent = state.downloadable ? "Download and verify" : "Where to get it";
    notes.hidden = !state.page;
  }

  function report(text, bad = false) {
    result.hidden = !text;
    result.textContent = text;
    result.classList.toggle("bad", bad);
  }

  look.addEventListener("click", async () => {
    look.disabled = true;
    report("Asking api.github.com…");
    try {
      const state = await invoke("update_check_now");
      show(state);
      // Always say what the look found, even when nothing changed, so the
      // button never seems to do nothing.
      // The time as Rust wrote it, so it follows the time format setting.
      const at = state.last_check || "just now";
      report(
        state.waiting
          ? `Looked at ${at}: version ${state.waiting} is out.`
          : `Looked at ${at}: ${state.current} is the newest; nothing to update.`,
      );
    } catch (error) {
      report(String(error), true);
    } finally {
      look.disabled = false;
    }
  });

  download.addEventListener("click", async () => {
    download.disabled = true;
    command.hidden = true;
    report("Starting…");
    try {
      const done = await invoke("update_download");
      report(done.message, !done.file && !done.page);
      page = done.page;
      notes.hidden = !page;
      if (done.command) {
        command.textContent = done.command;
        command.hidden = false;
      }
    } catch (error) {
      report(String(error), true);
    } finally {
      download.disabled = false;
    }
  });

  // The release page opens in the browser; nothing on it is read here.
  notes.addEventListener("click", () => {
    if (page) invoke("sheet_open_link", { url: page }).catch((error) => report(String(error), true));
  });

  listen("update-step", (event) => report(String(event.payload)));

  invoke("update_status")
    .then(show)
    .catch((error) => {
      status.textContent = `Could not read what was seen before: ${error}`;
    });

  // Monitors to offer for the pet, where the desktop says (Hyprland).
  const monitors = byId("pet_monitors");
  invoke("pet_outputs")
    .then((names) => {
      for (const name of names) {
        const option = document.createElement("option");
        option.value = name;
        option.textContent = "This monitor";
        monitors.append(option);
      }
    })
    .catch(() => {});
})();
