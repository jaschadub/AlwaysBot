// The settings window: shows a few values from the configuration and hands
// them back. Checking and saving happen in Rust.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const byId = (id) => document.getElementById(id);

  const TEXT = [
    "name",
    "personality",
    "brain",
    "fallback",
    "direct_url",
    "direct_model",
    "voice_engine",
    "voice_name",
    "language",
    "hotkey",
    "quiet_hours",
  ];
  const CHECKS = ["easter_eggs", "follow_up"];
  const BRAINS = {
    symbiont: "Symbiont (with your permissions)",
    direct: "A model directly (local or API)",
    "claude-code": "Claude Code",
    codex: "Codex",
    cursor: "Cursor",
  };
  const ENGINES = {
    auto: "Kokoro when its server runs, otherwise Piper",
    server: "Speech server (Kokoro)",
    piper: "Piper",
  };

  const form = byId("form");
  const status = byId("status");
  const save = byId("save");
  const persona = byId("persona");
  const personality = byId("personality");
  const threshold = byId("wake_threshold");
  let personas = [];

  function say(text, bad = false) {
    status.textContent = text;
    status.classList.toggle("bad", bad);
  }

  function addOptions(select, values, labels) {
    for (const value of values) {
      const option = document.createElement("option");
      option.value = value;
      option.textContent = labels[value] ?? value;
      select.append(option);
    }
  }

  function showDirect() {
    const uses = byId("brain").value === "direct" || byId("fallback").value === "direct";
    byId("direct").hidden = !uses;
  }

  function showThreshold() {
    byId("wake_value").textContent = Number(threshold.value).toFixed(2);
  }

  function fill(page) {
    personas = page.choices.personas;
    addOptions(byId("brain"), page.choices.brains, BRAINS);
    addOptions(byId("fallback"), page.choices.brains, BRAINS);
    addOptions(byId("voice_engine"), page.choices.voice_engines, ENGINES);
    for (const choice of personas) {
      const option = document.createElement("option");
      option.value = choice.name;
      option.textContent = `${choice.name}: ${choice.summary}`;
      persona.append(option);
    }

    for (const id of TEXT) byId(id).value = page.settings[id];
    for (const id of CHECKS) byId(id).checked = page.settings[id];
    threshold.value = page.settings.wake_threshold;
    const current = personas.find((p) => p.personality === page.settings.personality);
    persona.value = current ? current.name : "";
    showDirect();
    showThreshold();
  }

  function read() {
    const settings = { wake_threshold: Number(threshold.value) };
    for (const id of TEXT) settings[id] = byId(id).value;
    for (const id of CHECKS) settings[id] = byId(id).checked;
    return settings;
  }

  persona.addEventListener("change", () => {
    const choice = personas.find((p) => p.name === persona.value);
    if (choice) personality.value = choice.personality;
  });
  personality.addEventListener("input", () => {
    persona.value = "";
  });
  byId("brain").addEventListener("change", showDirect);
  byId("fallback").addEventListener("change", showDirect);
  threshold.addEventListener("input", showThreshold);
  form.addEventListener("input", () => say(""));

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    save.disabled = true;
    try {
      await invoke("save_settings", { settings: read() });
      say("Saved.");
    } catch (error) {
      say(`Not saved: ${error}`, true);
    } finally {
      save.disabled = false;
    }
  });

  invoke("get_settings")
    .then(fill)
    .catch((error) => {
      say(`The settings could not be read: ${error}`, true);
      save.disabled = true;
    });
})();
