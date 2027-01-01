// The welcome window: shows what Rust found on this computer and hands the
// user's picks back. Finding, downloading, checking keys and saving happen
// in Rust.
//
// Three kinds of brain can be picked at any time: a model on this computer
// (the default), a cloud service with an API key, or a coding agent. None of
// them depends on another, so the window never gets stuck on one. Where
// Symbiont runs, it is a fourth choice once its project is made.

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
  const service = byId("service");
  const key = byId("key");
  const keyStatus = byId("key_status");
  const cloudModel = byId("cloud_model");
  const agent = byId("agent");
  const desktopMode = byId("desktop_mode");
  let page = null;
  let downloading = false;
  let checking = false;
  let scanning = false;
  let sourceChosen = false;
  // The server address the model list came from; the pick counts only for it.
  let serverListed = "";
  let settingUp = false;
  // Models each service listed for a key that worked.
  const listed = {};

  // While Ollama is missing or stopped, look again now and then, so that
  // installing or starting it is noticed without a button press.
  const RECHECK_MS = 4000;
  let recheck = null;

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

  function source() {
    return document.querySelector('input[name="source"]:checked').value;
  }

  function setSource(value) {
    document.querySelector(`input[name="source"][value="${value}"]`).checked = true;
  }

  function currentService() {
    return page.services.find((s) => s.id === service.value);
  }

  // What would be saved: the brain, the service, the address and the model.
  function picked() {
    if (!page) return null;
    const kind = source();
    if (kind === "local") {
      if (!model.value) return null;
      return { service: "", ...JSON.parse(model.value) };
    }
    if (kind === "cloud") {
      const s = currentService();
      if (!s || !cloudModel.value || !s.has_key) return null;
      return { brain: "direct", service: s.id, base_url: s.base_url, model: cloudModel.value };
    }
    if (kind === "server") {
      const address = byId("server_url").value.trim();
      const chosen = byId("server_model").value;
      if (!address || !chosen || address !== serverListed) return null;
      return { brain: "my-server", service: "", base_url: address, model: chosen };
    }
    if (kind === "symbiont") {
      if (!page.symbiont_project) return null;
      return { brain: "symbiont", service: "", base_url: "", model: "" };
    }
    if (!agent.value) return null;
    return { brain: agent.value, service: "", base_url: "", model: "" };
  }

  function fillModels() {
    const before = model.value;
    model.replaceChildren();
    const step = page.step;
    for (const server of page.servers) {
      for (const m of server.models) {
        const value = {
          brain: "direct",
          base_url: server.base_url,
          model: m.name,
          key_env: server.key_env,
        };
        const size = m.size ? `, ${gb(m.size)}` : "";
        const element = option(JSON.stringify(value), `${m.name} (${server.name}${size})`);
        if (step.step === "use" && step.base_url === server.base_url && step.model === m.name) {
          element.selected = true;
        }
        model.append(element);
      }
    }
    if (before && [...model.options].some((o) => o.value === before)) model.value = before;
  }

  function showLocal() {
    const step = page.step;
    const servers = page.servers.filter((s) => s.models.length > 0);
    fillModels();
    byId("pick_row").hidden = servers.length === 0;
    byId("download_row").hidden = step.step !== "download";
    const missing = ["start_ollama", "install_ollama"].includes(step.step);
    byId("install_row").hidden = !missing;
    showUnsloth();

    if (step.step === "use") {
      const names = servers.map((s) => s.name).join(" and ");
      found.textContent = `Found ${names}. Pick a model and say hello to check that it answers.`;
    } else if (step.step === "download") {
      found.textContent =
        "Ollama runs, but it has no model to chat with yet. Download one; it stays on this computer.";
      if (!downloading) {
        download.replaceChildren();
        for (const d of page.downloads) {
          const element = option(d.model, `${d.model}: ${d.label}, ${d.about}`);
          element.selected = d.model === step.download.model;
          download.append(element);
        }
      }
    } else if (step.step === "unsloth") {
      found.textContent = "Found Unsloth.";
    } else {
      const d = step.download;
      found.textContent =
        "No model found on this computer yet. You can also pick an API key or a coding agent above.";
      const startable = step.step === "start_ollama";
      byId("start_ollama").hidden = !startable;
      byId("ollama_page").hidden = startable;
      // Without a terminal command (a Mac without Homebrew) only the
      // download page is offered.
      const command = startable ? page.ollama_start : page.ollama_install;
      byId("install_or").hidden = !command;
      byId("install_command").parentElement.hidden = !command;
      if (startable) {
        byId("install_text").textContent = "Ollama is installed but not running.";
        byId("install_or").textContent = "Or start it in a terminal:";
      } else {
        byId("install_text").textContent =
          "Ollama runs models on this computer. Install it from its download page.";
        byId("install_or").textContent = "Or install it in a terminal:";
      }
      byId("install_command").textContent = command || "";
      byId("install_then").textContent =
        `AlwaysBot notices when it runs and then offers ${d.model} (${d.label}, ${d.about}).`;
    }
    keepChecking(missing);
  }

  // Unsloth runs but cannot answer yet, whatever else was found.
  function showUnsloth() {
    const server = page.servers.find((s) => s.waiting);
    byId("unsloth_row").hidden = !server;
    if (!server) return;
    const token = server.waiting === "token";
    byId("unsloth_token_row").hidden = !token;
    byId("unsloth_text").textContent = token
      ? "Unsloth runs on this computer and wants an access token. Make one in Unsloth under Settings, API & Deploy, Access tokens, and paste it here."
      : "Unsloth runs on this computer but has no model loaded. Load one in Unsloth, then press Look again.";
  }

  async function connectUnsloth() {
    const server = page?.servers.find((s) => s.waiting === "token");
    const input = byId("unsloth_token");
    const said = byId("unsloth_status");
    const button = byId("unsloth_connect");
    if (!server || button.disabled) return;
    button.disabled = true;
    said.classList.remove("bad");
    said.textContent = "Asking Unsloth…";
    try {
      await invoke("connect_unsloth", { baseUrl: server.base_url, token: input.value });
      input.value = "";
      said.textContent = "";
      await scan();
    } catch (error) {
      said.classList.add("bad");
      said.textContent = String(error);
    }
    button.disabled = false;
  }

  function keepChecking(on) {
    if (on && !recheck) {
      recheck = setInterval(() => {
        if (!document.hidden && source() === "local") scan(true);
      }, RECHECK_MS);
    } else if (!on && recheck) {
      clearInterval(recheck);
      recheck = null;
    }
  }

  function fillServices() {
    if (service.options.length > 0) return;
    for (const s of page.services) service.append(option(s.id, s.name));
    if (page.current_service) service.value = page.current_service;
    byId("cloud_privacy").textContent = page.notes.cloud_privacy;
    byId("cloud_cost").textContent = page.notes.cloud_cost;
    byId("agent_privacy").textContent = page.notes.agent_privacy;
    byId("agent_cost").textContent = page.notes.agent_cost;
  }

  function showCloud() {
    const s = currentService();
    if (!s) return;
    key.placeholder = s.has_key ? "saved; paste a new key to replace it" : `your ${s.name} key`;
    if (!checking) {
      if (s.key_from_environment) {
        keyStatus.textContent = `Using the key in ${s.key_var} from the environment.`;
      } else if (s.has_key && !listed[s.id]) {
        keyStatus.textContent = "A key is saved. Check it to see the models.";
      } else if (!s.has_key) {
        keyStatus.textContent = "";
      }
    }
    const models = listed[s.id] || s.suggested;
    const before = cloudModel.value;
    cloudModel.replaceChildren();
    for (const m of models) cloudModel.append(option(m, m));
    if (before && models.includes(before)) cloudModel.value = before;
    cloudModel.disabled = !s.has_key;
  }

  function showAgents() {
    const before = agent.value;
    agent.replaceChildren();
    for (const [brain, label] of page.agents) agent.append(option(brain, label));
    if (before) agent.value = before;
    byId("agent_row").hidden = page.agents.length === 0;
    byId("agent_found").textContent =
      page.agents.length === 0
        ? "No coding agent found on this computer. Install Claude Code, Codex, Cursor's agent or opencode and sign in, then press Look again."
        : "The agent answers with your own sign-in.";
  }

  function show() {
    const kind = source();
    byId("local_part").hidden = kind !== "local";
    byId("cloud_part").hidden = kind !== "cloud";
    byId("agent_part").hidden = kind !== "agent";
    byId("server_part").hidden = kind !== "server";
    byId("symbiont_part").hidden = kind !== "symbiont";
    showSymbiont();
    showLocal();
    showCloud();
    showAgents();
    update();
  }

  function showSymbiont() {
    if (settingUp) return;
    byId("symbiont_set_up").hidden = !page?.symbiont_can_set_up;
    const found = byId("symbiont_found");
    if (found.classList.contains("bad")) return;
    found.textContent = page?.symbiont_project
      ? "Answers with the model set in your Symbiont project. What it may do is under Settings, Privacy."
      : page?.symbiont_can_set_up
        ? "Symbiont is installed. It answers through a project of its own, which this makes."
        : `There is no Symbiont project yet. To make one, ${page?.symbiont_steps ?? "see the docs"}, then open this window again.`;
  }

  async function setUpSymbiont() {
    const found = byId("symbiont_found");
    const button = byId("symbiont_set_up");
    settingUp = true;
    button.disabled = true;
    found.classList.remove("bad");
    found.textContent = "Setting Symbiont up…";
    try {
      await invoke("symbiont_set_up");
      settingUp = false;
      await scan(true);
    } catch (error) {
      found.textContent = `Symbiont could not be set up: ${error}`;
      found.classList.add("bad");
    }
    settingUp = false;
    button.disabled = false;
    update();
  }

  // Asks the server for its models; the address becomes the full one.
  async function checkServer() {
    const address = byId("server_url");
    const found = byId("server_found");
    const models = byId("server_model");
    if (!address.value.trim()) return;
    byId("server_check").disabled = true;
    checking = true;
    hello.hidden = true;
    found.classList.remove("bad");
    found.textContent = "Asking your server…";
    update();
    try {
      const result = await invoke("server_test", { address: address.value });
      address.value = result.base_url;
      serverListed = result.base_url;
      const before = models.value || page?.server.model;
      models.replaceChildren();
      for (const m of result.models) models.append(option(m.value, m.label));
      if (result.models.some((m) => m.value === before)) models.value = before;
      models.disabled = result.models.length === 0;
      found.textContent = result.summary;
    } catch (error) {
      serverListed = "";
      models.replaceChildren();
      models.disabled = true;
      found.textContent = String(error);
      found.classList.add("bad");
    }
    checking = false;
    byId("server_check").disabled = false;
    update();
  }

  function update() {
    const choice = picked();
    const askable = choice && ["direct", "my-server"].includes(choice.brain);
    tryIt.disabled = !askable || downloading || checking;
    save.disabled = !choice || downloading || checking;
    // A greyed-out button alone does not say what is missing.
    if (!status.classList.contains("bad")) {
      say(save.disabled && !downloading && !checking ? missingStep() : "");
    }
  }

  // What still stands between the user and Start chatting.
  function missingStep() {
    if (!page) return "";
    const kind = source();
    if (kind === "local") {
      return "Pick a model first, or choose an API key or a coding agent above.";
    }
    if (kind === "cloud") {
      const s = currentService();
      if (s && !s.has_key) return "Paste your key and press Check key first.";
      return "Pick a model first.";
    }
    if (kind === "server") return "Give your server's address and press Check first.";
    if (kind === "symbiont") return "Make the Symbiont project first, or choose another way above.";
    return "Install a coding agent first, or choose another way above.";
  }

  async function scan(quiet = false) {
    if (scanning) return;
    scanning = true;
    if (!quiet) {
      found.textContent = "Looking for models on this computer…";
      hello.hidden = true;
    }
    try {
      page = await invoke("setup_scan");
    } catch (error) {
      if (!quiet) found.textContent = `Could not look for models: ${error}`;
      scanning = false;
      return;
    }
    scanning = false;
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
      byId("title").textContent = "Change who answers";
      document.title = "Change who answers";
      byId("later").textContent = "Cancel";
    }
    // Symbiont confines tools with Linux features; elsewhere it is not offered.
    byId("symbiont_hint").hidden = !page.symbiont_offered;
    byId("symbiont_source").hidden = !page.symbiont_offered;
    fillServices();
    // Open on what is already set up when nothing local is ready.
    if (!sourceChosen && page.server.on) {
      setSource("server");
    } else if (!sourceChosen && page.step.step !== "use") {
      if (page.current_service) setSource("cloud");
    }
    const address = byId("server_url");
    const known = !address.value && page.server.address;
    if (known) address.value = page.server.address;
    show();
    if (known && source() === "server") checkServer();
  }

  async function sayHello() {
    const choice = picked();
    if (!choice) return;
    tryIt.disabled = true;
    hello.hidden = false;
    hello.classList.remove("bad");
    hello.textContent =
      choice.service === ""
        ? "Asking… the first answer can take a while while the model loads."
        : "Asking…";
    try {
      hello.textContent = await invoke("setup_hello", {
        name: byId("name").value,
        service: choice.service,
        baseUrl: choice.base_url,
        model: choice.model,
        keyEnv: choice.key_env ?? "",
      });
    } catch (error) {
      hello.classList.add("bad");
      hello.textContent = `No answer: ${error}`;
    }
    update();
  }

  async function checkKey() {
    const s = currentService();
    if (!s) return;
    checking = true;
    byId("check_key").disabled = true;
    keyStatus.classList.remove("bad");
    keyStatus.textContent = `Asking ${s.name}…`;
    update();
    try {
      const models = await invoke("check_service_key", { service: s.id, key: key.value });
      listed[s.id] = models;
      key.value = "";
      checking = false;
      await scan(true);
      keyStatus.textContent = `The key works. ${models.length} models to pick from.`;
    } catch (error) {
      keyStatus.classList.add("bad");
      keyStatus.textContent = String(error);
    }
    checking = false;
    byId("check_key").disabled = false;
    show();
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

  async function startOllama() {
    const button = byId("start_ollama");
    button.disabled = true;
    byId("install_then").textContent = "Starting Ollama…";
    try {
      await invoke("setup_start_ollama");
      // It takes a moment to listen; the regular checks pick it up.
      setTimeout(() => scan(true), 1500);
    } catch (error) {
      byId("install_then").textContent = String(error);
    }
    setTimeout(() => (button.disabled = false), 5000);
  }

  function openPage(url) {
    invoke("open_known_page", { url }).catch((error) => say(String(error), true));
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

  for (const radio of document.querySelectorAll('input[name="source"]')) {
    radio.addEventListener("change", () => {
      sourceChosen = true;
      hello.hidden = true;
      say("");
      if (page) show();
    });
  }
  for (const picker of [model, cloudModel, agent, byId("server_model")]) {
    picker.addEventListener("change", () => {
      hello.hidden = true;
      update();
    });
  }
  service.addEventListener("change", () => {
    hello.hidden = true;
    keyStatus.classList.remove("bad");
    keyStatus.textContent = "";
    key.value = "";
    show();
  });
  key.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      checkKey();
    }
  });
  byId("check_key").addEventListener("click", checkKey);
  byId("unsloth_connect").addEventListener("click", connectUnsloth);
  byId("unsloth_token").addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      connectUnsloth();
    }
  });
  byId("server_check").addEventListener("click", checkServer);
  byId("server_url").addEventListener("input", update);
  byId("server_url").addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      checkServer();
    }
  });
  byId("symbiont_set_up").addEventListener("click", setUpSymbiont);
  byId("key_page").addEventListener("click", () => {
    const s = currentService();
    if (s) openPage(s.key_page);
  });
  byId("ollama_page").addEventListener("click", () => openPage(page.ollama_download));
  byId("start_ollama").addEventListener("click", startOllama);
  tryIt.addEventListener("click", sayHello);
  downloadGo.addEventListener("click", startDownload);
  // The pet or the simple window: a switch, not one of the picks to save,
  // so it shows at once what it means. Where the pet cannot appear it goes
  // back to the window, with the reason below it.
  const refused = byId("pet_refused");
  const showMode = (pet) => {
    desktopMode.value = pet ? "pet" : "window";
    if (pet) refused.hidden = true;
  };
  const showRefusal = () => {
    invoke("pet_refusal")
      .then((refusal) => {
        if (!refusal) return;
        const { text } = refusal;
        byId("pet_refused_text").textContent = text.charAt(0).toUpperCase() + text.slice(1);
        byId("pet_restart").hidden = !refusal.restart;
        refused.hidden = false;
      })
      .catch((error) => console.error("pet_refusal", error));
  };
  const restart = byId("pet_restart").querySelector("button");
  restart.addEventListener("click", () => {
    restart.disabled = true;
    restart.textContent = "Restarting…";
    invoke("restart_as_pet").catch((error) => {
      restart.disabled = false;
      restart.textContent = "Restart as a pet";
      say(String(error), true);
    });
  });
  listen("pet-refused", showRefusal).then(showRefusal);
  listen("pet-mode", (event) => showMode(event.payload))
    .then(() => invoke("pet_mode"))
    .then(showMode)
    .catch((error) => console.error("pet_mode", error));
  desktopMode.addEventListener("change", () => {
    invoke("set_pet", { on: desktopMode.value === "pet" }).catch((error) => say(String(error), true));
  });
  byId("rescan").addEventListener("click", () => scan());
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
          service: choice.service,
          base_url: choice.base_url,
          model: choice.model,
          key_env: choice.key_env ?? "",
        },
      });
    } catch (error) {
      say(String(error), true);
      update();
    }
  });

  scan();
})();
