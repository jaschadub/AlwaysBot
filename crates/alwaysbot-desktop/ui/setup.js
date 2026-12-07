// The welcome window: shows what Rust found on this computer and hands the
// user's picks back. Finding, downloading and saving happen in Rust.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const byId = (id) => document.getElementById(id);

  const form = byId("form");
  const status = byId("status");
  const save = byId("save");
  const found = byId("found");
  const model = byId("model");
  const tryIt = byId("try");
  const hello = byId("hello");
  const download = byId("download");
  const downloadGo = byId("download_go");
  const bar = byId("download_bar");
  const downloadStatus = byId("download_status");
  let page = null;
  let downloading = false;

  function say(text, bad = false) {
    status.textContent = text;
    status.classList.toggle("bad", bad);
  }

  function option(value, label) {
    const element = document.createElement("option");
    element.value = value;
    element.textContent = label;
    return element;
  }

  const gb = (bytes) => `${(bytes / 1e9).toFixed(1)} GB`;

  // What the model picker holds: the brain, address and model as JSON.
  function picked() {
    if (!model.value) return null;
    return JSON.parse(model.value);
  }

  function fillModels() {
    model.replaceChildren();
    const step = page.step;
    for (const server of page.servers) {
      for (const m of server.models) {
        const value = { brain: "direct", base_url: server.base_url, model: m.name };
        const size = m.size ? `, ${gb(m.size)}` : "";
        const element = option(JSON.stringify(value), `${m.name} (${server.name}${size})`);
        if (step.step === "use" && step.base_url === server.base_url && step.model === m.name) {
          element.selected = true;
        }
        model.append(element);
      }
    }
    // A coding agent sends what you say off this computer, so it is never
    // picked for the user.
    if (model.options.length === 0 && page.agents.length > 0) {
      model.append(option("", "Download a model, or pick a coding agent"));
    }
    for (const [brain, label] of page.agents) {
      model.append(option(JSON.stringify({ brain, base_url: "", model: "" }), label));
    }
  }

  function show() {
    const step = page.step;
    const servers = page.servers.filter((s) => s.models.length > 0);
    fillModels();
    const any = page.agents.length > 0 || servers.length > 0;
    byId("pick_row").hidden = !any;
    byId("download_row").hidden = step.step !== "download";
    byId("install_row").hidden = !["start_ollama", "install_ollama"].includes(step.step);

    if (step.step === "use") {
      const names = servers.map((s) => s.name).join(" and ");
      found.textContent = `Found ${names}. Pick a model and say hello to check that it answers.`;
    } else if (step.step === "download") {
      found.textContent =
        "Ollama runs, but it has no model to chat with yet. Download one; it stays on this computer.";
      download.replaceChildren();
      for (const d of page.downloads) {
        const element = option(d.model, `${d.model}: ${d.label}, ${d.about}`);
        element.selected = d.model === step.download.model;
        download.append(element);
      }
    } else {
      const d = step.download;
      found.textContent = any
        ? "No local model found, but a coding agent is installed and can answer."
        : "No model found on this computer yet.";
      if (step.step === "start_ollama") {
        byId("install_text").textContent = "Ollama is installed but not running. Start it:";
        byId("install_command").textContent = "systemctl start ollama";
      } else {
        byId("install_text").textContent =
          "Ollama runs models on this computer. Install it in a terminal:";
        byId("install_command").textContent = page.ollama_install;
      }
      byId("install_then").textContent =
        `Then press Look again, and AlwaysBot offers ${d.model} (${d.label}, ${d.about}).`;
    }
    update();
  }

  function update() {
    const choice = picked();
    tryIt.disabled = !choice || choice.brain !== "direct" || downloading;
    save.disabled = !choice || downloading;
  }

  async function scan() {
    found.textContent = "Looking for models on this computer…";
    hello.hidden = true;
    try {
      page = await invoke("setup_scan");
    } catch (error) {
      found.textContent = `Could not look for models: ${error}`;
      return;
    }
    if (!byId("name").value) byId("name").value = page.name;
    if (byId("persona").options.length === 0) {
      byId("persona").append(
        option("", page.first_run ? "The usual: curious, warm, a little playful" : "Keep the current one"),
      );
      for (const p of page.personas) {
        byId("persona").append(option(p.name, `${p.name}: ${p.summary}`));
      }
    }
    if (!page.first_run) {
      byId("title").textContent = "Find a model";
    }
    show();
  }

  async function sayHello() {
    const choice = picked();
    if (!choice) return;
    tryIt.disabled = true;
    hello.hidden = false;
    hello.classList.remove("bad");
    hello.textContent = "Asking… the first answer can take a while while the model loads.";
    try {
      hello.textContent = await invoke("setup_hello", {
        name: byId("name").value,
        baseUrl: choice.base_url,
        model: choice.model,
      });
    } catch (error) {
      hello.classList.add("bad");
      hello.textContent = `No answer: ${error}`;
    }
    update();
  }

  async function startDownload() {
    if (page.step.step !== "download") return;
    downloading = true;
    downloadGo.disabled = true;
    bar.hidden = false;
    bar.removeAttribute("value");
    downloadStatus.textContent = "Starting the download…";
    update();
    try {
      await invoke("setup_download", { baseUrl: page.step.base_url, model: download.value });
      downloadStatus.textContent = "Downloaded.";
      downloading = false;
      await scan();
    } catch (error) {
      downloadStatus.textContent = `The download failed: ${error}`;
    }
    downloading = false;
    downloadGo.disabled = false;
    bar.hidden = true;
    update();
  }

  listen("setup-download", (event) => {
    const p = event.payload;
    if (p.total && p.completed != null) {
      bar.max = p.total;
      bar.value = p.completed;
      downloadStatus.textContent = `${gb(p.completed)} of ${gb(p.total)}`;
    } else if (p.status) {
      downloadStatus.textContent = p.status;
    }
  });

  model.addEventListener("change", () => {
    hello.hidden = true;
    update();
  });
  tryIt.addEventListener("click", sayHello);
  downloadGo.addEventListener("click", startDownload);
  byId("rescan").addEventListener("click", scan);
  byId("later").addEventListener("click", () => {
    invoke("hide").catch((error) => say(String(error), true));
  });

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const choice = picked();
    if (!choice) return;
    save.disabled = true;
    try {
      await invoke("setup_finish", {
        choice: {
          name: byId("name").value,
          persona: byId("persona").value,
          brain: choice.brain,
          base_url: choice.base_url,
          model: choice.model,
        },
      });
    } catch (error) {
      say(String(error), true);
      update();
    }
  });

  scan();
})();
