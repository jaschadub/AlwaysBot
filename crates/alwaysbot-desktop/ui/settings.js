// The settings window: shows a few values from the configuration and hands
// them back. Checking and saving happen in Rust.

(() => {
  "use strict";

  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const byId = (id) => document.getElementById(id);

  const TEXT = [
    "name",
    "personality",
    "location",
    "units",
    "clock",
    "brain",
    "fallback",
    "cloud_fallback",
    "memory_tidy",
    "direct_url",
    "direct_model",
    "direct_key",
    "server_url",
    "server_model",
    "agent_model",
    "claude_code_folder",
    "voice_engine",
    "voice_name",
    "piper_voice",
    "microphone",
    "speakers",
    "language",
    "second_language",
    "second_voice",
    "hotkey",
    "selection_hotkey",
    "quiet_hours",
    "hearing_words",
    "permissions",
    "character",
    "theme",
    "sheet",
    "vision_model",
    "notification_ignore",
    "pet_monitor",
    "pet_workspace",
    "updates_channel",
    "brief_time",
    "brief_days",
    "brief_location",
    "brief_calendar_tool",
    "brief_mail_tool",
    "brief_calendar_from",
    "brief_calendar_files",
    "brief_calendar_link",
    "brief_mail_from",
    "brief_mail_folder",
    "brief_notmuch_query",
    "brief_imap_server",
    "brief_imap_user",
    "brief_imap_password",
    "brief_imap_folder",
  ];
  // Coding agent brains with a model picker: the brain's name and the
  // element ids' prefix. The picker's last entry reveals a text box.
  const AGENTS = {
    "claude-code": "claude_code",
    codex: "codex",
    cursor: "cursor",
    opencode: "opencode",
  };
  const OTHER = "-other"; // no model name starts with -
  const CHECKS = [
    "claude_code_keep_session",
    "easter_eggs",
    "follow_up",
    "echo_cancel",
    "talk_over",
    "text_only",
    "mute_during_calls",
    "quiet_during_video",
    "stricter_wake_during_media",
    "check_wake_word",
    "check_follow_up",
    "pause_music_on_wake",
    "now_playing",
    "share_now_playing",
    "quick_finish",
    "start_early",
    "pet_surprises",
    "pet_stunts",
    "pet_visitors",
    "pet_puff",
    "memory_tidy_ask",
    "pet_sweat",
    "pet_music",
    "pet_video",
    "pet_gestures",
    "info_sheet",
    "canvas_tiling",
    "clipboard_help",
    "screen_questions",
    "notifications",
    "agent_calls",
    "updates_check",
    "autostart",
    "brief_enabled",
    "brief_calendar",
    "brief_weather",
    "brief_reminders",
    "brief_mail",
  ];
  const BRAINS = {
    symbiont: "Symbiont (with your permissions)",
    direct: "A model on this computer",
    api: "A model API with your key (OpenAI, Anthropic, OpenRouter)",
    "my-server": "My server (a home GPU)",
    openclaw: "OpenClaw (its own permissions; may use the cloud)",
    hermes: "Hermes Agent (its own permissions; may use the cloud)",
    "claude-code": "Claude Code",
    codex: "Codex",
    cursor: "Cursor",
    opencode: "opencode",
  };
  const ENGINES = {
    auto: "Best available (Kokoro, Piper or the system voice)",
    server: "Kokoro (speech server)",
    piper: "Piper",
  };

  const form = byId("form");
  const status = byId("status");
  const save = byId("save");
  const persona = byId("persona");
  const personality = byId("personality");
  const threshold = byId("wake_threshold");
  const pause = byId("pause_seconds");
  const followUp = byId("follow_up_seconds");
  const activity = byId("pet_activity");
  const chatHide = byId("pet_chat_hide_minutes");
  const ACTIVITY = ["calm", "easygoing", "usual", "lively", "very lively"];
  let personas = [];

  // ---- Tabs. The window opens on the tab used last.
  const TAB_KEY = "alwaysbot.settings.tab";
  const tabs = [...document.querySelectorAll('[role="tab"]')];

  function showTab(name, focus = false) {
    const tab = tabs.find((t) => t.dataset.tab === name) ?? tabs[0];
    for (const other of tabs) {
      const chosen = other === tab;
      other.setAttribute("aria-selected", String(chosen));
      other.tabIndex = chosen ? 0 : -1;
      byId(other.getAttribute("aria-controls")).hidden = !chosen;
    }
    if (focus) tab.focus();
    try {
      localStorage.setItem(TAB_KEY, tab.dataset.tab);
    } catch {
      // Nowhere to remember it; the window opens on the first tab.
    }
    window.scrollTo(0, 0);
    // The preview was drawn while hidden: draw it again at its size.
    if (tab.dataset.tab === "pet") sendPreview();
  }

  for (const tab of tabs) {
    tab.addEventListener("click", () => showTab(tab.dataset.tab));
    tab.addEventListener("keydown", (event) => {
      const at = tabs.indexOf(tab);
      const to = {
        ArrowRight: at + 1,
        ArrowLeft: at - 1,
        Home: 0,
        End: tabs.length - 1,
      }[event.key];
      if (to === undefined) return;
      event.preventDefault();
      showTab(tabs[(to + tabs.length) % tabs.length].dataset.tab, true);
    });
  }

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

  function addChoices(select, choices) {
    for (const choice of choices) {
      const option = document.createElement("option");
      option.value = choice.value;
      option.textContent = choice.label;
      select.append(option);
    }
  }

  // Each engine has its own voices; show the ones that can be heard.
  function showVoices() {
    const engine = byId("voice_engine").value;
    byId("server_voice").hidden = engine === "piper";
    byId("piper_voice_row").hidden = engine === "server";
  }

  function showNotices(notices) {
    const hotkey = byId("hotkey_notice");
    hotkey.textContent = notices.hotkey ?? "";
    hotkey.hidden = !notices.hotkey;
    byId("window_notice").textContent = notices.window ?? "";
    byId("desktop_notes").hidden = !notices.window;
  }

  // One line per voice feature: whether it works, and what it does or
  // still needs. Text only; the details hold file paths.
  let voiceStatus = [];

  function showVoiceStatus(lines) {
    voiceStatus = lines ?? [];
    const typed = typedWakePhrase();
    const list = byId("voice_status");
    list.replaceChildren();
    for (const line of voiceStatus) {
      const item = document.createElement("li");
      item.classList.toggle("ready", line.ready);
      const mark = document.createElement("span");
      mark.className = "mark";
      mark.textContent = line.ready ? "✓" : "○";
      mark.setAttribute("aria-label", line.ready ? "ready" : "not set up");
      const label = document.createElement("span");
      label.textContent = line.label;
      const detail = document.createElement("span");
      detail.className = "detail";
      // The wake word's line names the saved phrase; say the one typed.
      detail.textContent = typed
        ? line.detail.replaceAll(`"${voiceSetup.wake_phrase}"`, () => `"${typed}"`)
        : line.detail;
      item.append(mark, label, detail);
      list.append(item);
    }
  }

  // ---- The microphone test. Rust listens and sends `mic-level` while it
  // does, then `mic-heard`.
  const micButton = byId("mic_test");
  const micResult = byId("mic_result");
  let micRunning = false;

  let micHearing = false;

  function showLevel({ level, mark, hearing }) {
    // Say whether the user is being heard, so Stop is pressed knowingly.
    if (micRunning && !wake.running && Boolean(hearing) !== micHearing) {
      micHearing = Boolean(hearing);
      micResultText(
        micHearing
          ? "Hearing you… it stops by itself when you pause, or press Stop when you are done."
          : "Listening… say a few words. Speech has to reach the line on the bar.",
      );
    }
    const percent = Math.round(level * 100);
    byId("mic_level").style.width = `${percent}%`;
    byId("mic_meter").setAttribute("aria-valuenow", String(percent));
    if (mark > 0) byId("mic_mark").style.left = `${Math.round(mark * 100)}%`;
  }

  function micResultText(text, kind = "") {
    micResult.textContent = text;
    micResult.classList.toggle("heard", kind === "heard");
    micResult.classList.toggle("bad", kind === "bad");
  }

  function micDone() {
    micRunning = false;
    micHearing = false;
    micButton.textContent = "Say something";
  }

  micButton.addEventListener("click", async () => {
    // Teaching the wake word uses the same microphone; it has its own Stop.
    if (wake.running) return;
    if (micRunning) {
      invoke("mic_test_stop").catch(() => {});
      return;
    }
    try {
      await invoke("mic_test");
      micRunning = true;
      micButton.textContent = "Stop";
      micResultText("Listening… say a few words. Speech has to reach the line on the bar.");
    } catch (error) {
      micResultText(`The test could not start: ${error}`, "bad");
    }
  });

  listen("mic-level", (event) => showLevel(event.payload));
  listen("mic-heard", (event) => {
    const outcome = event.payload;
    if (wake.running) {
      wakeHeard(outcome);
      return;
    }
    micDone();
    if (outcome.kind === "heard") micResultText(`I heard: “${outcome.text}”`, "heard");
    else if (outcome.kind === "recorded") micResultText(outcome.advice, "heard");
    else if (outcome.kind === "nothing") micResultText(`Nothing heard. ${outcome.advice}`, "bad");
    else micResultText(`The test could not run: ${outcome.error}`, "bad");
  });

  // ---- Setting voice up here: downloads and the wake word. Rust does
  // the work and says how far it got; this only shows it.
  let voiceSetup = null;

  // The wake phrase a name typed in the Bot tab but not saved yet will
  // have, or null when nothing changes: no new name, or a phrase of its own
  // in the configuration.
  function typedWakePhrase() {
    if (!voiceSetup || !loaded) return null;
    const name = byId("name").value.trim();
    if (!name || name === loaded.name) return null;
    if (voiceSetup.wake_phrase !== `hey ${loaded.name.toLowerCase()}`) return null;
    const phrase = `hey ${name.toLowerCase()}`;
    return phrase === voiceSetup.wake_phrase ? null : phrase;
  }

  // The Voice tab follows the name as it is typed.
  function showTypedName() {
    if (!voiceSetup || wake.running) return;
    showVoiceStatus(voiceStatus);
    showVoiceSetup(voiceSetup);
  }

  function showVoiceSetup(setup) {
    voiceSetup = setup;
    if (!setup) return;
    byId("get_hearing_row").hidden = setup.hearing_mb === 0;
    byId("get_hearing").textContent = `Download speech recognition (${setup.hearing_mb} MB)`;
    // A Piper voice is no use without the program that speaks it: the
    // download brings it along, or, where it cannot, the voice is offered
    // once Piper is installed.
    const piperReady = setup.piper_found || setup.piper_comes_along;
    byId("get_voice_row").hidden = setup.voice_mb === 0 || !piperReady;
    byId("get_voice").textContent = `Download a voice (${setup.voice_mb} MB)`;
    byId("get_voice_hint").textContent = setup.piper_comes_along
      ? "Amy, a US English voice, and Piper, the program that speaks it, so the bot answers " +
        "out loud. It runs on this computer." +
        (setup.system_voice ? ` Until then the bot speaks with ${setup.system_voice}.` : "")
      : "Amy, a US English voice for Piper, so the bot answers out loud.";
    byId("piper_missing").hidden = piperReady;
    byId("piper_missing_lead").textContent = setup.voice_mb === 0
      ? "The Piper voice is downloaded, but Piper, the program that speaks it, is not " +
        "installed. In a terminal:"
      : "For a natural voice, install Piper, the program that speaks Piper voices; a voice " +
        "to download is offered here once it is installed. In a terminal:";
    byId("piper_install").textContent = setup.piper_install;
    byId("piper_missing_tail").textContent = ", then open the settings again." +
      (setup.system_voice ? ` Until then the bot speaks with ${setup.system_voice}.` : "");
    byId("teach_wake_row").hidden = false;
    // A wake word taught for an old name: offered as a new one to teach,
    // since the saved one listens for the old name. Only the new name is
    // shown. Teaching records the saved name, so a typed one is saved first.
    const typed = typedWakePhrase();
    const phrase = typed ?? setup.wake_phrase;
    const renamed = Boolean(setup.wake_taught_as) && !typed;
    byId("try_wake").hidden = !setup.wake_saved || renamed || Boolean(typed);
    byId("teach_wake").disabled = Boolean(typed);
    byId("teach_wake").textContent = setup.wake_saved && !renamed && !typed
      ? `Teach “${phrase}” again`
      : `Teach it “${phrase}”`;
    const hint = byId("teach_wake_hint");
    hint.classList.toggle("bad", renamed);
    hint.textContent = typed
      ? `Save the new name first, then teach it “${phrase}”.`
      : renamed
        ? "The saved wake word is from before the bot was renamed. " +
          `Teach it “${phrase}” so it wakes to its new name.`
        : setup.wake_saved
          ? "A wake word is saved. Teach it again if it often misses you."
          : `Say “${phrase}” five times, the way you normally would, and the bot ` +
            "wakes to your voice without a button.";
  }

  async function refreshVoice() {
    try {
      const page = await invoke("voice_page");
      showVoiceSetup(page.voice_setup);
      showVoiceStatus(page.voice_status);
    } catch (error) {
      byId("download_result").textContent = String(error);
    }
  }

  const mb = (bytes) => Math.round(bytes / 1e6);
  let downloading = false;

  async function download(part) {
    if (downloading) return;
    downloading = true;
    byId("get_hearing").disabled = true;
    byId("get_voice").disabled = true;
    byId("download_progress").hidden = false;
    byId("download_bar").removeAttribute("value");
    const result = byId("download_result");
    result.classList.remove("bad");
    result.textContent = "Starting the download…";
    try {
      await invoke("voice_download", { part });
      result.textContent =
        part === "hearing"
          ? "Speech recognition is in place. Try the microphone test below."
          : "The voice is in place.";
    } catch (error) {
      result.textContent = `The download failed: ${error}`;
      result.classList.add("bad");
    }
    downloading = false;
    byId("get_hearing").disabled = false;
    byId("get_voice").disabled = false;
    byId("download_progress").hidden = true;
    await refreshVoice();
  }

  listen("voice-download", (event) => {
    const { done, total } = event.payload;
    const bar = byId("download_bar");
    bar.max = total;
    bar.value = done;
    byId("download_result").textContent = `${mb(done)} of ${mb(total)} MB`;
  });

  byId("get_hearing").addEventListener("click", () => download("hearing"));
  byId("get_voice").addEventListener("click", () => download("voice"));
  byId("download_stop").addEventListener("click", () => {
    invoke("voice_download_stop").catch(() => {});
  });

  // Teaching the wake word: five recordings in a row on the microphone
  // test's meter, then Rust builds it, picks its strictness from the
  // recordings and the bot starts using it.
  const wake = { running: false, trying: false, taken: 0, needed: 5 };
  const teach = byId("teach_wake");
  const teachHint = byId("teach_wake_hint");

  function wakeAsk() {
    const phrase = voiceSetup ? voiceSetup.wake_phrase : "its name";
    teachHint.textContent = `Say “${phrase}” now (${wake.taken + 1} of ${wake.needed}).`;
  }

  function wakeEnd(text, bad = false) {
    wake.running = false;
    micDone();
    teach.textContent = voiceSetup ? `Teach “${voiceSetup.wake_phrase}” again` : "Teach it again";
    teachHint.textContent = text;
    teachHint.classList.toggle("bad", bad);
  }

  async function wakeRecord(first) {
    try {
      await invoke("wake_record", { first });
      micRunning = true;
      wakeAsk();
    } catch (error) {
      wakeEnd(`It could not record: ${error}`, true);
    }
  }

  function wakeHeard(outcome) {
    if (wake.trying) {
      wakeTried(outcome);
      return;
    }
    if (outcome.kind === "took") {
      wake.taken = outcome.taken;
      wake.needed = outcome.needed;
      if (wake.taken >= wake.needed) {
        teachHint.textContent = "Got them all. Building the wake word…";
        invoke("wake_finish").catch((error) => wakeEnd(String(error), true));
      } else {
        // A short breath between recordings.
        teachHint.textContent = `Got it (${wake.taken} of ${wake.needed}).`;
        setTimeout(() => wake.running && wakeRecord(false), 900);
      }
    } else if (outcome.kind === "wake_saved") {
      wake.running = false;
      // The strictness was picked from the recordings and saved; show it
      // so saving the settings keeps it.
      threshold.value = outcome.threshold;
      threshold.dispatchEvent(new Event("input"));
      const note = outcome.clear
        ? ""
        : " Your takes sounded close to other sounds, so it may wake by accident; " +
          "teaching it again in a quieter spot usually helps.";
      refreshVoice().then(() =>
        wakeEnd(
          `Saved, with strictness ${outcome.threshold.toFixed(2)}. Say “${outcome.phrase}” ` +
            `and the bot listens.${note}`,
          !outcome.clear,
        ),
      );
    } else if (outcome.kind === "nothing") {
      // Try the same recording again rather than give up.
      teachHint.textContent = `Nothing heard. ${outcome.advice} Say it again…`;
      setTimeout(() => wake.running && wakeRecord(false), 1500);
    } else {
      wakeEnd(`It could not record: ${outcome.error ?? outcome.advice ?? ""}`, true);
    }
  }

  // Trying the saved wake word: one recording, scored against it and shown
  // beside the strictness, so a weak wake word can be told apart from a
  // microphone that hears nothing.
  const tryButton = byId("try_wake");

  function tryEnd(text, bad = false) {
    wake.running = false;
    wake.trying = false;
    micDone();
    tryButton.textContent = "Try the wake word";
    teachHint.textContent = text;
    teachHint.classList.toggle("bad", bad);
  }

  function wakeTried(outcome) {
    if (outcome.kind === "nothing") {
      tryEnd(`Nothing heard, so the microphone is the problem, not the wake word. ${outcome.advice}`, true);
      return;
    }
    if (outcome.kind !== "wake_score") {
      tryEnd(`The try did not work: ${outcome.error ?? outcome.advice ?? ""}`, true);
      return;
    }
    const bar = Number(threshold.value);
    const score = outcome.score;
    const numbers = `Score ${score.toFixed(2)}, strictness ${bar.toFixed(2)}`;
    if (score >= bar) {
      tryEnd(`${numbers}: that would wake it.`);
    } else if (score >= bar * 0.75) {
      tryEnd(
        `${numbers}: close, but it would not wake. Say it the way you taught it, or lower ` +
          "the strictness a little.",
        true,
      );
    } else {
      tryEnd(
        `${numbers}: the microphone heard you, but that did not sound like the wake word it ` +
          "learned. Teaching it again usually helps.",
        true,
      );
    }
  }

  tryButton.addEventListener("click", async () => {
    if (wake.trying) {
      invoke("mic_test_stop").catch(() => {});
      return;
    }
    if (wake.running || micRunning) return;
    wake.running = true;
    wake.trying = true;
    teachHint.classList.remove("bad");
    tryButton.textContent = "Stop";
    try {
      await invoke("wake_try");
      micRunning = true;
      const phrase = voiceSetup ? voiceSetup.wake_phrase : "its name";
      teachHint.textContent = `Say “${phrase}” once, as you would to wake it.`;
    } catch (error) {
      tryEnd(`The try could not start: ${error}`, true);
    }
  });

  teach.addEventListener("click", () => {
    if (wake.trying) return;
    if (wake.running) {
      wake.running = false;
      invoke("mic_test_stop").catch(() => {});
      wakeEnd("Stopped. Nothing was saved.");
      return;
    }
    if (micRunning) return;
    wake.running = true;
    wake.taken = 0;
    teachHint.classList.remove("bad");
    teach.textContent = "Stop";
    wakeRecord(true);
  });

  // ---- Voice previews: a short line in the voice picked here, without
  // saving. Rust makes it and the bot says it; `voice-preview` says
  // whether it could.
  let previewing = null;

  function previewText(id, text, bad = false) {
    const line = byId(id);
    line.textContent = text;
    line.classList.toggle("bad", bad);
  }

  async function previewVoice(second) {
    const id = second ? "preview_second_result" : "preview_result";
    previewText(id, "Getting the voice ready…");
    try {
      await invoke("preview_voice", { settings: read(), second });
      previewing = id;
    } catch (error) {
      previewText(id, String(error), true);
    }
  }

  byId("preview_voice").addEventListener("click", () => previewVoice(false));
  byId("preview_second").addEventListener("click", () => previewVoice(true));
  listen("voice-preview", (event) => {
    if (!previewing) return;
    const refused = event.payload;
    previewText(previewing, refused ?? "", Boolean(refused));
    previewing = null;
  });

  function showSecondLanguage() {
    byId("second_voice_row").hidden = byId("second_language").value === "";
  }
  // How to turn on each personal agent's endpoint, and its model name.
  const AGENT_HINTS = {
    openclaw:
      "Turn on gateway.http.endpoints.chatCompletions.enabled in OpenClaw's configuration " +
      "and set OPENCLAW_GATEWAY_TOKEN for AlwaysBot too. Agent: openclaw/default, or the id of " +
      "another agent such as main.",
    hermes:
      "Put API_SERVER_ENABLED=true and an API_SERVER_KEY in ~/.hermes/.env, run `hermes gateway`, " +
      "and set API_SERVER_KEY for AlwaysBot too. Agent: hermes-agent.",
  };

  // What the model fields under the brain picker are for: a model on this
  // computer, a paid API with a key, the model on this computer that stands
  // in for the user's server, or the fallback (either of the first two).
  function directMode() {
    const brain = byId("brain").value;
    if (brain === "direct") return "local";
    if (brain === "api") return "api";
    if (brain === "my-server") return "standin";
    return byId("fallback").value === "direct" ? "fallback" : null;
  }

  function showDirect() {
    const brain = byId("brain").value;
    const mode = directMode();
    byId("direct").hidden = mode === null;
    byId("server_row").hidden = brain !== "my-server";
    byId("agent_row").hidden = !(brain in AGENT_HINTS);
    showSymbiont();
    byId("agent_hint").textContent = AGENT_HINTS[brain] ?? "";
    // Only the Symbiont brain runs tools, so only it reads the preset.
    byId("permissions").disabled = brain !== "symbiont";
    byId("permissions_off").hidden = brain === "symbiont";
    // A model on this computer and the stand-in never go to a paid API;
    // a paid API never needs an address typed.
    if ((mode === "local" || mode === "standin") && serviceOf(byId("direct_url").value)) {
      byId("direct_url").value = LOCAL_URL;
      byId("direct_model").value = "";
    }
    byId("standin_head").hidden = mode !== "standin";
    byId("direct_service_row").hidden = mode !== "api" && mode !== "fallback";
    byId("direct_service_label").textContent = mode === "api" ? "Service" : "Runs";
    byId("direct_service").options[0].textContent =
      mode === "api" ? "Pick a service…" : "On this computer or your own server";
    byId("direct_url_row").hidden = mode === "api";
    byId("direct_url_label").textContent = mode === "standin" ? "Its address on this computer" : "Model address";
    byId("direct_model_label").textContent = {
      api: "Model",
      standin: "Model on this computer",
      local: "Model",
    }[mode] ?? "Model";
    byId("find_models").hidden = mode === "standin";
    showService();
  }

  // Cloud services the direct brain can use, from the page.
  let services = [];
  const LOCAL_URL = "http://127.0.0.1:11434/v1";

  function serviceOf(url) {
    const bare = url.trim().replace(/\/+$/, "");
    return services.find((s) => s.base_url === bare);
  }

  function fillServices(page) {
    services = page.choices.services;
    const picker = byId("direct_service");
    for (const s of services) {
      const element = document.createElement("option");
      element.value = s.id;
      element.textContent = `${s.name}, with an API key (cloud)`;
      picker.append(element);
    }
    for (const note of document.querySelectorAll("[data-note]")) {
      note.textContent = page.choices.notes[note.dataset.note];
    }
  }

  // Shows the key box and the privacy and cost notes for a cloud service.
  function showService() {
    const s = serviceOf(byId("direct_url").value);
    byId("direct_service").value = s ? s.id : "";
    const suggestions = byId("direct_models");
    suggestions.replaceChildren();
    for (const model of s?.suggested ?? []) {
      const element = document.createElement("option");
      element.value = model;
      suggestions.append(element);
    }
    byId("direct_key_row").hidden = !s;
    byId("direct_notes").hidden = !s;
    if (!s) return;
    const key = byId("direct_key");
    key.placeholder = s.has_key ? "saved; paste a new key to replace it" : `your ${s.name} key`;
    byId("direct_key_state").textContent = s.key_from_environment
      ? `Using the key in ${s.key_var} from the environment.`
      : `Kept in AlwaysBot's folder, readable only by you, and never shown again here. ` +
        `It is checked when the bot answers. Make one at ${s.key_page}.`;
  }

  function pickService() {
    const id = byId("direct_service").value;
    const s = services.find((x) => x.id === id);
    const before = serviceOf(byId("direct_url").value);
    if (s) {
      byId("direct_url").value = s.base_url;
      if (before !== s) byId("direct_model").value = s.suggested[0] || "";
    } else if (before) {
      byId("direct_url").value = LOCAL_URL;
      byId("direct_model").value = "";
    }
    showService();
  }

  // The server's model picker: the models the Test button found, and the
  // one in use even before a test.
  function fillServerModels(models, current) {
    const select = byId("server_model");
    select.replaceChildren();
    addChoices(select, models);
    if (current && !models.some((model) => model.value === current)) {
      addChoices(select, [{ value: current, label: current }]);
    }
    select.value = current || (models[0]?.value ?? "");
  }

  async function testServer() {
    const found = byId("server_found");
    const button = byId("server_test");
    button.disabled = true;
    found.textContent = "Asking your server…";
    found.classList.remove("bad");
    try {
      const result = await invoke("server_test", { address: byId("server_url").value });
      byId("server_url").value = result.base_url;
      fillServerModels(result.models, byId("server_model").value);
      found.textContent = result.summary;
    } catch (error) {
      found.textContent = String(error);
      found.classList.add("bad");
    } finally {
      button.disabled = false;
    }
  }

  // Symbiont answers through a project of its own. Without one, a button
  // makes it.
  let symbiont = null;

  function showSymbiont() {
    const used = [byId("brain").value, byId("fallback").value].includes("symbiont");
    byId("symbiont_row").hidden = !used || !symbiont || symbiont.project;
    if (!symbiont || symbiont.project) return;
    byId("symbiont_set_up").hidden = !symbiont.can_set_up;
    byId("symbiont_state").textContent = symbiont.can_set_up
      ? "Symbiont answers through a project of its own, which is not there yet."
      : `There is no Symbiont project yet. To make one, ${symbiont.steps ?? "see the docs"}.`;
  }

  async function setUpSymbiont() {
    const state = byId("symbiont_state");
    const button = byId("symbiont_set_up");
    button.disabled = true;
    state.classList.remove("bad");
    state.textContent = "Setting Symbiont up…";
    try {
      state.textContent = await invoke("symbiont_set_up");
      button.hidden = true;
    } catch (error) {
      state.textContent = `Symbiont could not be set up: ${error}`;
      state.classList.add("bad");
    } finally {
      button.disabled = false;
    }
  }

  function showCloudFallback() {
    byId("cloud_fallback_row").hidden = byId("fallback").value === "";
  }

  function showAgentModels() {
    const used = [byId("brain").value, byId("fallback").value];
    for (const [brain, key] of Object.entries(AGENTS)) {
      byId(`${key}_row`).hidden = !used.includes(brain);
    }
  }

  function showModelBox(key) {
    byId(`${key}_model`).hidden = byId(`${key}_pick`).value !== OTHER;
  }

  // Fills an agent's picker and points it at the model in use; a model
  // that is not in the list shows in the text box.
  function fillModels(key, choices) {
    const pick = byId(`${key}_pick`);
    addChoices(pick, [...choices, { value: OTHER, label: "Another model…" }]);
    pick.addEventListener("change", () => {
      showModelBox(key);
      if (pick.value === OTHER) byId(`${key}_model`).focus();
    });
  }

  function showModel(key, current) {
    const listed = choices[`${key}_models`].some((choice) => choice.value === current);
    byId(`${key}_pick`).value = listed ? current : OTHER;
    byId(`${key}_model`).value = listed ? "" : current;
    showModelBox(key);
  }

  function readModel(key) {
    const pick = byId(`${key}_pick`).value;
    return pick === OTHER ? byId(`${key}_model`).value : pick;
  }

  function showPause() {
    byId("pause_value").textContent = `${Number(pause.value).toFixed(1)} s`;
  }

  function showFollowUp() {
    const seconds = Number(followUp.value);
    byId("follow_up_value").textContent = seconds > 0 ? `${seconds} s` : "off";
    byId("follow_up_row").hidden = !byId("follow_up").checked;
  }

  function showThreshold() {
    byId("wake_value").textContent = Number(threshold.value).toFixed(2);
  }

  function showActivity() {
    byId("pet_activity_value").textContent = ACTIVITY[Number(activity.value) - 1] ?? "";
  }

  function showChatHide() {
    const minutes = Number(chatHide.value);
    byId("pet_chat_hide_value").textContent = minutes > 0 ? `${minutes} min` : "never";
  }

  // ---- The character picker and its preview. The preview is a page of
  // its own (preview.html) that gets the pack by message.
  const preview = byId("character_preview");
  let previewReady = false;
  let previewSpec = null;
  let aboutCharacter = new Map();

  function sendPreview() {
    if (!previewReady || !previewSpec) return;
    const theme = document.documentElement.dataset.theme ?? "dark";
    // The pack is no secret; "*" because the app's pages may have an opaque
    // origin. Replies are trusted by where they come from, not by origin.
    preview.contentWindow.postMessage({ spec: previewSpec, theme, glow: currentGlow() }, "*");
  }

  const currentGlow = () =>
    document.documentElement.style.getPropertyValue("--glow").trim() || undefined;

  // A new accent: the preview's eyes take its glow without starting over.
  function sendGlow() {
    if (!previewReady) return;
    const theme = document.documentElement.dataset.theme ?? "dark";
    preview.contentWindow.postMessage({ theme, glow: currentGlow() }, "*");
  }

  function showCharacter() {
    const id = byId("character").value;
    byId("character_about").textContent = aboutCharacter.get(id) ?? "";
    invoke("character", { id })
      .then((spec) => {
        previewSpec = spec;
        sendPreview();
      })
      .catch((error) => console.error("character", error));
  }

  window.addEventListener("message", (event) => {
    if (event.source !== preview.contentWindow) return;
    if (event.data?.ready) {
      previewReady = true;
      sendPreview();
    }
  });
  new MutationObserver(sendPreview).observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme"],
  });

  function fillCharacters(choices) {
    addChoices(byId("character"), choices.characters);
    aboutCharacter = new Map(choices.character_details.map((d) => [d.value, d.label]));
    byId("characters_folder").textContent = choices.characters_folder;
    const broken = byId("broken_characters");
    broken.textContent = choices.broken_characters
      .map((pack) => `${pack.value} was left out: ${pack.label}`)
      .join("\n");
    broken.hidden = choices.broken_characters.length === 0;
  }

  // Tools answered "always" or "never", each with a way to ask again.
  // Answers for reading the clipboard are kept with them, under a name no
  // tool can have ("clipboard to cloud"), and listed with the clipboard.
  const CLIPBOARD = "clipboard to ";
  function fillStanding() {
    invoke("standing_answers")
      .then((all) => {
        const answers = all.filter(({ tool }) => !tool.startsWith(CLIPBOARD));
        const clipboard = all.filter(({ tool }) => tool.startsWith(CLIPBOARD));
        const clipboardList = byId("clipboard_standing");
        clipboardList.replaceChildren();
        for (const { tool, allow } of clipboard) {
          const key = tool.slice(CLIPBOARD.length);
          const place = { "this-computer": "this computer", "my-server": "your server", cloud: "the cloud" }[key] ?? key;
          const item = document.createElement("li");
          const name = document.createElement("span");
          name.textContent = `Brain on ${place}: ${allow ? "reads without asking" : "never reads"}`;
          const forget = document.createElement("button");
          forget.type = "button";
          forget.textContent = "Ask again";
          forget.addEventListener("click", () =>
            invoke("forget_standing", { tool }).then(fillStanding).catch((e) => say(String(e), true)),
          );
          item.append(name, forget);
          clipboardList.append(item);
        }
        byId("clipboard_standing_row").hidden = clipboard.length === 0;
        const list = byId("standing");
        list.replaceChildren();
        for (const { tool, allow } of answers) {
          const item = document.createElement("li");
          const name = document.createElement("span");
          name.textContent = `${tool}: ${allow ? "always runs" : "never runs"}`;
          const forget = document.createElement("button");
          forget.type = "button";
          forget.textContent = "Ask again";
          forget.addEventListener("click", () =>
            invoke("forget_standing", { tool }).then(fillStanding).catch((e) => say(String(e), true)),
          );
          item.append(name, forget);
          list.append(item);
        }
        byId("standing_row").hidden = answers.length === 0;
      })
      .catch((error) => console.error("standing_answers", error));
  }

  // ---- Light or dark and the accent. A choice shows in this window at
  // once; the other windows change when it is saved.
  let accents = [];
  function fillAccents(list) {
    accents = list;
    const box = byId("accents");
    box.replaceChildren();
    for (const accent of list) {
      const label = document.createElement("label");
      const input = document.createElement("input");
      input.type = "radio";
      input.name = "accent";
      input.value = accent.value;
      const swatch = document.createElement("span");
      swatch.className = "swatch";
      swatch.dataset.accent = accent.value;
      label.append(input, swatch, accent.label);
      box.append(label);
    }
  }

  // ---- The pet's size: small, medium or large.
  // How tall each choice's figure is drawn: as the pet sizes are to each
  // other (0.75, 1, 1.5).
  const FIGURE = { small: 18, medium: 24, large: 36 };
  function fillSizes(list) {
    const box = byId("pet_sizes");
    box.replaceChildren();
    for (const size of list) {
      const label = document.createElement("label");
      const input = document.createElement("input");
      input.type = "radio";
      input.name = "pet_size";
      input.value = size.value;
      // A figure that grows with the size, to pick by eye.
      const figure = document.createElement("span");
      figure.className = "size-figure";
      figure.style.setProperty("--tall", `${FIGURE[size.value] ?? FIGURE.medium}px`);
      figure.setAttribute("aria-hidden", "true");
      label.append(input, figure, size.label);
      box.append(label);
    }
  }

  function showSize(value) {
    for (const input of form.querySelectorAll('input[name="pet_size"]')) {
      input.checked = input.value === value;
    }
  }

  function readSize() {
    return form.querySelector('input[name="pet_size"]:checked')?.value ?? loaded?.pet_size ?? "medium";
  }

  function readAccent() {
    return form.querySelector('input[name="accent"]:checked')?.value ?? "character";
  }

  function showAccent(value) {
    const known = form.querySelector(`input[name="accent"][value="${CSS.escape(value)}"]`);
    // A color from a newer version: nothing is ticked, and it is kept.
    for (const input of form.querySelectorAll('input[name="accent"]')) input.checked = false;
    if (known) known.checked = true;
  }

  // Swatches in the colors of the theme the window shows; the character's
  // own from the character picked above.
  function paintSwatches(theme, characterTints) {
    for (const swatch of form.querySelectorAll(".swatch")) {
      const accent = accents.find((a) => a.value === swatch.dataset.accent);
      const color = accent?.value === "character" ? characterTints?.accent : accent?.[theme];
      if (color) swatch.style.setProperty("--swatch", color);
    }
  }

  // "The character's style" says which style that is for the character
  // picked above.
  let sheetLabels = {};
  function nameCharacterSheet(style) {
    const option = byId("sheet").querySelector('option[value="character"]');
    if (option && sheetLabels[style]) option.textContent = `The character's style (${sheetLabels[style]})`;
  }

  async function previewLook() {
    const character = byId("character").value;
    const theme = byId("theme").value || "system";
    try {
      const [look, own] = await Promise.all([
        invoke("preview_look", { theme, accent: readAccent(), character, sheet: byId("sheet").value || null }),
        invoke("preview_look", { theme, accent: "character", character, sheet: null }),
      ]);
      window.alwaysbotPreviewing = true;
      window.alwaysbotLook(look);
      sendGlow();
      paintSwatches(look.theme, own.palette[look.theme]);
      nameCharacterSheet(own.sheet);
    } catch (error) {
      console.error("preview_look", error);
    }
  }

  function fill(page) {
    fillStanding();
    personas = page.choices.personas;
    addChoices(byId("theme"), page.choices.themes);
    fillAccents(page.choices.accents);
    addChoices(byId("sheet"), page.choices.sheets);
    sheetLabels = Object.fromEntries(page.choices.sheets.map((c) => [c.value, c.label]));
    fillServices(page);
    addOptions(byId("brain"), page.choices.main_brains ?? page.choices.brains, BRAINS);
    addOptions(byId("fallback"), page.choices.brains, {
      ...BRAINS,
      direct: "A model directly (this computer or an API key)",
    });
    addOptions(byId("voice_engine"), page.choices.voice_engines, ENGINES);
    addChoices(byId("voice_name"), page.choices.voices);
    addChoices(byId("piper_voice"), page.choices.piper_voices);
    addChoices(byId("microphone"), page.choices.microphones);
    addChoices(byId("speakers"), page.choices.speakers);
    addChoices(byId("language"), page.choices.languages);
    addChoices(byId("second_language"), page.choices.second_languages);
    addChoices(byId("second_voice"), page.choices.second_voices);
    addChoices(byId("permissions"), page.choices.permissions);
    fillCharacters(page.choices);
    byId("autostart_box").hidden = !page.choices.autostart_supported;
    byId("canvas_box").hidden = /Mac|Windows/.test(navigator.userAgent);
    byId("tools_box").hidden = page.choices.permissions.length === 0;
    fillSizes(page.choices.pet_sizes);
    byId("voice_hint").textContent = page.choices.voices_from_server
      ? "These are the voices your speech server has."
      : "The speech server is not running, so these are Kokoro's usual English voices.";
    if (page.choices.sound_server) {
      byId("devices_hint").textContent =
        `${page.choices.sound_server} shares the sound devices between programs, so it decides ` +
        "which microphone and speakers are used. Choose them in your desktop's sound settings.";
    }
    showNotices(page.notices);
    const deviceNotice = byId("device_notice");
    deviceNotice.textContent = page.choices.device_notice ?? "";
    deviceNotice.hidden = !page.choices.device_notice;
    symbiont = page.symbiont;
    showVoiceSetup(page.voice_setup);
    showVoiceStatus(page.voice_status);
    for (const choice of personas) {
      const option = document.createElement("option");
      option.value = choice.name;
      option.textContent = `${choice.name}: ${choice.summary}`;
      persona.append(option);
    }
    choices = page.choices;
    for (const key of Object.values(AGENTS)) fillModels(key, choices[`${key}_models`]);
    showValues(page.settings);
    loaded = page.settings;
    markSaved();
  }

  // Closing with changes not saved asks first (the window's close button
  // checks with Rust, which asks here once).
  let savedAs = null;
  let closeAfterSave = false;
  const unsavedBar = byId("unsaved");
  function changed() {
    return savedAs !== null && JSON.stringify(read()) !== savedAs;
  }
  function tellUnsaved() {
    invoke("settings_unsaved", { changed: changed() }).catch(() => {});
  }
  function markSaved() {
    savedAs = JSON.stringify(read());
    unsavedBar.hidden = true;
    tellUnsaved();
  }
  listen("close-asked", () => {
    unsavedBar.hidden = false;
    unsavedBar.scrollIntoView({ block: "nearest" });
    byId("unsaved_keep").focus();
  });
  byId("unsaved_save").addEventListener("click", () => {
    closeAfterSave = true;
  });
  byId("unsaved_discard").addEventListener("click", () => {
    invoke("close_settings").catch(() => {});
  });
  byId("unsaved_keep").addEventListener("click", () => {
    unsavedBar.hidden = true;
    tellUnsaved();
  });

  // What the window was last filled with from the saved configuration.
  // Saving sends it along, so only what was changed here is written.
  let loaded = null;
  let choices = null;

  // Under the units: what "Automatic" picks for the place typed so far.
  const UNITS_HINT = byId("units_hint").textContent.trim();
  let unitsAsked = 0;
  async function showUnits() {
    const hint = byId("units_hint");
    if (byId("units").value !== "auto") {
      hint.textContent = UNITS_HINT;
      return;
    }
    const asked = ++unitsAsked;
    try {
      const now = await invoke("automatic_units", { location: byId("location").value });
      if (asked === unitsAsked) hint.textContent = `Automatic: ${now}. ${UNITS_HINT}`;
    } catch {
      hint.textContent = UNITS_HINT;
    }
  }

  // Under the time format: what "Automatic" picks on this computer.
  const CLOCK_HINT = byId("clock_hint").textContent.trim();
  async function showClock() {
    const hint = byId("clock_hint");
    if (byId("clock").value !== "auto") {
      hint.textContent = CLOCK_HINT;
      return;
    }
    try {
      const now = await invoke("automatic_clock");
      hint.textContent = `Automatic: ${now}. ${CLOCK_HINT}`;
    } catch {
      hint.textContent = CLOCK_HINT;
    }
  }

  function showValues(settings) {
    fillServerModels([], settings.server_model);
    for (const id of TEXT) byId(id).value = settings[id];
    // A style from a newer version: kept, under its own name, until the
    // user picks another.
    if (settings.sheet && byId("sheet").value !== settings.sheet) {
      addChoices(byId("sheet"), [{ value: settings.sheet, label: settings.sheet }]);
      byId("sheet").value = settings.sheet;
    }
    for (const id of CHECKS) byId(id).checked = settings[id];
    if (/Mac/.test(navigator.userAgent)) {
      // macOS does not let AlwaysBot watch notifications yet: shown off and
      // greyed out, with the reason beside it, and saved as off.
      byId("notifications").checked = false;
      byId("notifications").disabled = true;
      byId("notification_ignore").disabled = true;
    }
    threshold.value = settings.wake_threshold;
    pause.value = settings.pause_seconds;
    followUp.value = settings.follow_up_seconds ?? 8;
    activity.value = settings.pet_activity;
    chatHide.value = settings.pet_chat_hide_minutes ?? 0;
    const current = personas.find((p) => p.personality === settings.personality);
    persona.value = current ? current.name : "";
    for (const key of Object.values(AGENTS)) showModel(key, settings[`${key}_model`]);
    showDirect();
    showAgentModels();
    showCloudFallback();
    showVoices();
    showSecondLanguage();
    showThreshold();
    showPause();
    showFollowUp();
    showActivity();
    showChatHide();
    showCharacter();
    showTextOnly();
    showUnits();
    showClock();
    showAccent(settings.accent);
    showSize(settings.pet_size);
    showBriefDays();
    briefSaved = { link: settings.brief_link_saved === true, password: settings.brief_password_saved === true };
    // The saved ticks stand; showBriefParts only unticks what has no source.
    byId("brief_calendar").disabled = false;
    byId("brief_mail").disabled = false;
    showBriefSources();
    findBriefSources();
    previewLook();
  }

  // The brief's days: the checkboxes stand for the hidden comma list.
  const briefDays = () => [...document.querySelectorAll(".brief-days input[data-day]")];
  function showBriefDays() {
    const on = byId("brief_days").value.split(",").map((d) => d.trim().toLowerCase());
    for (const box of briefDays()) box.checked = on.includes(box.dataset.day);
  }
  for (const box of briefDays()) {
    box.addEventListener("change", () => {
      byId("brief_days").value = briefDays()
        .filter((b) => b.checked)
        .map((b) => b.dataset.day)
        .join(", ");
    });
  }

  // The brief's calendar and mail: the rows for the source picked. With
  // "whichever is set up", the rows that already hold something.
  const CALENDAR_ROWS = {
    files: ["brief_files_row", "brief_calendar_files"],
    link: ["brief_link_row", null],
    tool: ["brief_calendar_tool_row", "brief_calendar_tool"],
  };
  const MAIL_ROWS = {
    folder: ["brief_folder_row", "brief_mail_folder"],
    notmuch: ["brief_notmuch_row", null],
    imap: ["brief_imap_row", "brief_imap_server"],
    tool: ["brief_mail_tool_row", "brief_mail_tool"],
  };
  function showRows(rows, picked, saved) {
    for (const [from, [row, field]] of Object.entries(rows)) {
      const filled = field ? byId(field).value.trim() !== "" : saved[from] === true;
      byId(row).hidden = picked ? picked !== from : !filled;
    }
  }
  let briefSaved = { link: false, password: false };
  function showBriefSources() {
    const linkSaved = briefSaved.link;
    const passwordSaved = briefSaved.password;
    showRows(CALENDAR_ROWS, byId("brief_calendar_from").value, { link: linkSaved });
    showRows(MAIL_ROWS, byId("brief_mail_from").value, {});
    byId("brief_calendar_link").placeholder = linkSaved
      ? "saved; paste a new link to replace it"
      : "https://… or webcal://…";
    byId("brief_link_state").textContent = linkSaved
      ? "A link is saved."
      : "The calendar's secret or private iCal address, not its web page. Pick your calendar below for the steps.";
    byId("brief_link_forget").hidden = !linkSaved;
    byId("brief_imap_password").placeholder = passwordSaved
      ? "saved; type a new one to replace it"
      : "";
    byId("brief_password_state").textContent = passwordSaved
      ? "A password is saved."
      : "Gmail, iCloud, Yahoo and others need an app password, made in the account's security settings. Mail bridges on this computer (Proton Mail Bridge) work too.";
    byId("brief_password_forget").hidden = !passwordSaved;
    showBriefParts();
  }
  // Where each calendar service keeps the link to paste, step by step.
  // Text between ** is shown bold: the names as they appear on screen.
  const LINK_STEPS = {
    google: {
      open: ["Open Google Calendar's settings", "https://calendar.google.com/calendar/r/settings"],
      steps: [
        "Open Google Calendar in a browser on a computer. The phone app does not have this setting.",
        "Click the gear icon at the top right, then **Settings**.",
        "On the left, under **Settings for my calendars**, click the calendar you want (usually your own name).",
        "Click **Integrate calendar**.",
        "Copy **Secret address in iCal format** (it ends in basic.ics) and paste it above.",
      ],
      notes: [
        "Not the \"Public address\" or \"Public URL\" on the same page: those work only for public calendars.",
        "Missing on a work or school account? The organization's admin can turn it off.",
        "Anyone with this address can see the calendar. If it leaks, click **Reset** next to it and paste the new one here.",
      ],
    },
    outlook: {
      open: ["Open Outlook's calendar", "https://outlook.live.com/calendar/"],
      steps: [
        "Open Outlook on the web and go to the calendar.",
        "Open **Settings**, then **Calendar**, then **Shared calendars**.",
        "Under **Publish a calendar**, pick the calendar and **Can view all details**, then click **Publish**.",
        "Copy the **ICS** link (not the HTML one) and paste it above.",
      ],
      notes: [
        "Work accounts may not allow publishing; the admin decides.",
        "Anyone with the link can see the calendar. Unpublish there to stop it.",
      ],
    },
    icloud: {
      open: ["Open iCloud Calendar", "https://www.icloud.com/calendar/"],
      steps: [
        "Open iCloud.com/calendar on a computer and sign in.",
        "Point at the calendar in the sidebar and click its info button.",
        "Turn on **Public Calendar**.",
        "Click **Copy** and paste the link above (it starts with webcal://, which works).",
      ],
      notes: ["Anyone with the link can see the calendar. Turn Public Calendar off to stop it."],
    },
    proton: {
      open: ["Open Proton Calendar", "https://calendar.proton.me/"],
      steps: [
        "Open calendar.proton.me in a browser (the phone apps cannot do this).",
        "Open **Settings**, **All settings**, **Calendars**, and pick the calendar.",
        "Under **Share with anyone**, click **Create link** and pick **Full view**.",
        "Click **Copy link** and paste it above.",
      ],
      notes: ["Sharing by link needs a paid Proton plan. Anyone with the link can see the calendar."],
    },
    fastmail: {
      open: ["Open Fastmail", "https://app.fastmail.com/"],
      steps: [
        "In Fastmail, open **Settings**, then **Calendars**, and click the calendar to edit it.",
        "Under **Publish**, turn on **Full event details**.",
        "Copy the address that appears, click **Save**, and paste it above.",
      ],
      notes: ["Anyone with the link can see the calendar. **Reset URL** there makes a new one."],
    },
    other: {
      steps: [
        "Look in your calendar's settings for sharing, publishing or \"integrate\".",
        "Copy the address marked iCal, ICS or subscribe. It usually ends in .ics or starts with webcal://.",
        "Paste it above. A link to the calendar's web page will not work.",
      ],
      notes: [
        "Calendars that sync to this computer (vdirsyncer, khal, Evolution, Thunderbird exports) need no link: pick \"Calendar files on this computer\" instead.",
      ],
    },
  };
  function withBold(parent, text) {
    text.split("**").forEach((part, i) => {
      if (!part) return;
      if (i % 2) {
        const strong = document.createElement("strong");
        strong.textContent = part;
        parent.append(strong);
      } else {
        parent.append(part);
      }
    });
  }
  function showLinkSteps() {
    const box = byId("brief_link_steps");
    const help = LINK_STEPS[byId("brief_link_service").value];
    box.replaceChildren();
    box.hidden = !help;
    if (!help) return;
    const list = document.createElement("ol");
    for (const step of help.steps) {
      const item = document.createElement("li");
      withBold(item, step);
      list.append(item);
    }
    box.append(list);
    for (const note of help.notes) {
      const line = document.createElement("p");
      withBold(line, note);
      box.append(line);
    }
    if (help.open) {
      const [label, url] = help.open;
      const button = document.createElement("button");
      button.type = "button";
      button.className = "link";
      button.textContent = label;
      button.addEventListener("click", () => {
        invoke("sheet_open_link", { url }).catch((error) => {
          byId("brief_link_state").textContent = String(error);
        });
      });
      const line = document.createElement("p");
      line.append(button);
      box.append(line);
    }
  }
  byId("brief_link_service").addEventListener("change", showLinkSteps);
  byId("brief_calendar_from").addEventListener("change", showBriefSources);
  byId("brief_mail_from").addEventListener("change", showBriefSources);

  // Calendar and Unread mail stay unticked until there is somewhere to
  // read them from; once something is set up below, they tick themselves.
  const filled = (id) => byId(id).value.trim() !== "";
  function briefPartReady(part) {
    if (part === "calendar") {
      return (
        byId("brief_calendar_from").value !== "" ||
        briefSaved.link ||
        ["brief_calendar_files", "brief_calendar_link", "brief_calendar_tool"].some(filled)
      );
    }
    return (
      byId("brief_mail_from").value !== "" ||
      ["brief_mail_folder", "brief_imap_server", "brief_mail_tool"].some(filled)
    );
  }
  function showBriefParts() {
    for (const part of ["calendar", "mail"]) {
      const box = byId(`brief_${part}`);
      const ready = briefPartReady(part);
      if (!ready) {
        box.checked = false;
      } else if (box.disabled) {
        box.checked = true;
      }
      box.disabled = !ready;
      box.parentElement.title = ready ? "" : "Set up where it comes from below first.";
    }
  }
  for (const id of [
    "brief_calendar_files",
    "brief_calendar_link",
    "brief_calendar_tool",
    "brief_mail_folder",
    "brief_imap_server",
    "brief_mail_tool",
  ]) {
    byId(id).addEventListener("input", showBriefParts);
  }

  async function forgetBriefSecret(which) {
    try {
      await invoke("brief_forget", { which });
      briefSaved[which] = false;
      showBriefSources();
    } catch (error) {
      say(String(error), true);
    }
  }
  byId("brief_link_forget").addEventListener("click", () => forgetBriefSecret("link"));
  byId("brief_password_forget").addEventListener("click", () => forgetBriefSecret("password"));

  // What is already on this computer, offered as one-click choices.
  async function findBriefSources() {
    let found = [];
    try {
      found = await invoke("brief_find");
    } catch {
      found = [];
    }
    const list = byId("brief_found_list");
    list.replaceChildren();
    for (const item of found) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "secondary";
      button.textContent = `${item.part === "calendar" ? "Calendar" : "Mail"}: ${item.label}`;
      button.addEventListener("click", () => {
        if (item.part === "calendar") {
          byId("brief_calendar_from").value = item.from;
          if (item.from === "files") byId("brief_calendar_files").value = item.value;
        } else {
          byId("brief_mail_from").value = item.from;
          if (item.from === "folder") byId("brief_mail_folder").value = item.value;
          if (item.from === "imap") {
            byId("brief_imap_server").value = item.value;
            if (item.user) byId("brief_imap_user").value = item.user;
          }
        }
        showBriefSources();
      });
      list.append(button);
    }
    byId("brief_found").hidden = found.length === 0;
  }

  async function testBrief() {
    const shown = byId("brief_tested");
    const button = byId("brief_test");
    button.disabled = true;
    shown.textContent = "Reading…";
    shown.classList.remove("bad");
    try {
      const lines = await invoke("brief_test", { settings: read() });
      shown.textContent = lines.join("\n");
      shown.classList.toggle("bad", lines.some((line) => line.includes("could not be read")));
    } catch (error) {
      shown.textContent = String(error);
      shown.classList.add("bad");
    } finally {
      button.disabled = false;
    }
  }
  byId("brief_test").addEventListener("click", testBrief);

  // With text only on, the voice's own options do not matter.
  function showTextOnly() {
    byId("voice_options").hidden = byId("text_only").checked;
  }

  function read() {
    const settings = {
      wake_threshold: Number(threshold.value),
      pause_seconds: Number(pause.value),
      follow_up_seconds: Number(followUp.value),
      pet_activity: Number(activity.value),
      pet_chat_hide_minutes: Number(chatHide.value),
    };
    for (const id of TEXT) settings[id] = byId(id).value;
    for (const id of CHECKS) settings[id] = byId(id).checked;
    for (const key of Object.values(AGENTS)) settings[`${key}_model`] = readModel(key);
    settings.pet_size = readSize();
    settings.brief_link_saved = briefSaved.link;
    settings.brief_password_saved = briefSaved.password;
    settings.accent = form.querySelector('input[name="accent"]:checked')?.value ?? loaded?.accent ?? "character";
    return settings;
  }

  persona.addEventListener("change", () => {
    const choice = personas.find((p) => p.name === persona.value);
    if (choice) personality.value = choice.personality;
  });
  personality.addEventListener("input", () => {
    persona.value = "";
  });
  byId("voice_engine").addEventListener("change", showVoices);
  byId("second_language").addEventListener("change", showSecondLanguage);
  byId("character").addEventListener("change", () => {
    showCharacter();
    previewLook();
  });
  byId("theme").addEventListener("change", previewLook);
  byId("name").addEventListener("input", showTypedName);
  byId("units").addEventListener("change", showUnits);
  byId("clock").addEventListener("change", showClock);
  byId("location").addEventListener("input", showUnits);
  byId("accents").addEventListener("change", previewLook);
  byId("sheet").addEventListener("change", previewLook);
  byId("text_only").addEventListener("change", showTextOnly);
  for (const id of ["brain", "fallback"]) {
    byId(id).addEventListener("change", () => {
      showDirect();
      showAgentModels();
      showCloudFallback();
    });
  }
  threshold.addEventListener("input", showThreshold);
  pause.addEventListener("input", showPause);
  followUp.addEventListener("input", showFollowUp);
  byId("follow_up").addEventListener("change", showFollowUp);
  activity.addEventListener("input", showActivity);
  chatHide.addEventListener("input", showChatHide);
  form.addEventListener("input", () => say(""));
  form.addEventListener("input", tellUnsaved);
  form.addEventListener("change", tellUnsaved);

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    save.disabled = true;
    try {
      const switched = await invoke("save_settings", { settings: read(), loaded });
      window.alwaysbotPreviewing = false;
      await refresh();
      markSaved();
      say(switched ? "Saved. Restart AlwaysBot (or your own Symbiont) for the new permissions." : "Saved.");
      if (closeAfterSave) invoke("close_settings").catch(() => {});
    } catch (error) {
      say(`Not saved: ${error}`, true);
    } finally {
      save.disabled = false;
      closeAfterSave = false;
    }
  });

  // Shows the saved configuration again, keeping what was changed here and
  // not saved yet. Used after a save and when another window, such as Find
  // a model, saved a change.
  async function refresh() {
    if (!loaded) return;
    const page = await invoke("get_settings");
    const shown = read();
    const values = { ...page.settings };
    for (const [key, value] of Object.entries(shown)) {
      if (JSON.stringify(value) !== JSON.stringify(loaded[key])) values[key] = value;
    }
    showValues(values);
    loaded = page.settings;
    // A new name is a new wake phrase: the Voice tab's list, its teach
    // button and hint say the new one. Not while it is being taught.
    if (!wake.running) {
      showVoiceSetup(page.voice_setup);
      showVoiceStatus(page.voice_status);
    }
  }

  // The desktop turned light or dark: show the window's choice in the new
  // theme.
  // Pet mode is not a saved setting but a switch, like the tray's: it
  // changes the moment it is picked. On a desktop without a tray this is
  // the only way to it.
  const modePet = byId("mode_pet");
  const modeWindow = byId("mode_window");
  function showMode(pet) {
    modePet.checked = pet;
    modeWindow.checked = !pet;
  }
  invoke("pet_mode")
    .then(showMode)
    .catch(() => {});
  for (const choice of [modePet, modeWindow]) {
    choice.addEventListener("change", () => {
      invoke("set_pet", { on: modePet.checked }).catch((error) => say(String(error), true));
    });
  }
  listen("pet-mode", (event) => {
    showMode(event.payload);
    if (event.payload) petRestart.hidden = true;
  });
  // Help with what was copied needs a program to read the clipboard.
  invoke("clipboard_missing")
    .then((package_) => {
      if (!package_) return;
      const notice = byId("clipboard_missing");
      notice.textContent = `Not available: ${package_} is missing. Install it with sudo apt install ${package_}.`;
      notice.hidden = false;
    })
    .catch(() => {});

  // Where the pet can only roam through XWayland (stock GNOME), say so
  // here too, with the face's Restart as a pet.
  const petRestart = byId("pet_restart");
  const petRestartButton = byId("pet_restart_button");
  invoke("pet_needs_restart")
    .then((needed) => {
      petRestart.hidden = !needed;
    })
    .catch(() => {});
  petRestartButton.addEventListener("click", () => {
    petRestartButton.disabled = true;
    petRestartButton.textContent = "Restarting…";
    invoke("restart_as_pet").catch((error) => {
      petRestartButton.disabled = false;
      petRestartButton.textContent = "Restart as a pet";
      say(String(error), true);
    });
  });

  listen("look", () => previewLook());

  listen("config-changed", () => {
    refresh()
      .then(() => say("Updated with a change made in another window."))
      .catch((error) => console.error("refresh", error));
  });

  // ---- The character store. Only a click goes online; Rust does the
  // downloading and checking and hands back plain data.
  const store = byId("store");
  const storeItems = byId("store_items");
  const storeStatus = byId("store_status");

  function storeButton(label, action) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "secondary";
    button.textContent = label;
    button.addEventListener("click", () => action(button));
    return button;
  }

  // One message for whatever went wrong, with a button that does the
  // same thing again.
  const storeAgain = byId("store_again");
  let storeRetry = null;
  storeAgain.addEventListener("click", () => storeRetry?.());
  function storeFailed(text, retry) {
    storeStatus.textContent = text;
    storeRetry = retry;
    storeAgain.hidden = false;
  }

  function busy(text) {
    storeStatus.textContent = text;
    storeAgain.hidden = true;
    for (const button of storeItems.querySelectorAll("button")) button.disabled = true;
  }

  function refilled(list, choose) {
    const picker = byId("character");
    const current = picker.value;
    picker.replaceChildren();
    fillCharacters(list);
    const ids = list.characters.map((c) => c.value);
    picker.value = choose && ids.includes(choose) ? choose : ids.includes(current) ? current : "robot";
    showCharacter();
    previewLook();
  }

  // Pictures come one by one as items are shown, and are kept while the
  // window is open.
  const storePictures = new Map();
  function storePicture(item, holder) {
    if (!item.has_picture) return;
    const shown = (src) => {
      if (!src) return;
      const img = document.createElement("img");
      img.src = src;
      img.alt = "";
      holder.replaceWith(img);
    };
    if (storePictures.has(item.id)) {
      storePictures.get(item.id).then(shown);
      return;
    }
    holder.classList.add("loading");
    const asked = invoke("store_picture", { id: item.id }).catch(() => {
      // Not kept, so the next time the item is shown asks again.
      storePictures.delete(item.id);
      return null;
    });
    storePictures.set(item.id, asked);
    asked.then(shown).finally(() => holder.classList.remove("loading"));
  }

  function addedOn(day) {
    const date = day ? new Date(`${day}T12:00:00`) : null;
    if (!date || Number.isNaN(date.getTime())) return "";
    return `Added ${date.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" })}.`;
  }

  // The store's own numbers, from its list: votes people left on the
  // store's GitHub page and the maintainers' picks. AlwaysBot only shows them.
  function storeStanding(item) {
    const votes = item.popularity === 1 ? "1 vote" : `${item.popularity} votes`;
    if (item.featured != null) return item.popularity > 0 ? `Featured, ${votes}.` : "Featured.";
    return item.popularity > 0 ? `${votes[0].toUpperCase()}${votes.slice(1)}.` : "";
  }

  function storeItem(item) {
    const li = document.createElement("li");
    li.className = "store-item";
    const blank = document.createElement("div");
    blank.className = "no-picture";
    li.append(blank);
    storePicture(item, blank);
    const text = document.createElement("div");
    const name = document.createElement("h3");
    name.textContent = item.name;
    const about = document.createElement("p");
    about.className = "hint";
    about.textContent = item.description;
    const by = document.createElement("p");
    by.className = "hint";
    by.textContent = `By ${item.author}, ${item.license}, ${item.size}. ${addedOn(item.added)} ${storeStanding(item)}`
      .replace(/\s+/g, " ")
      .trim();
    const actions = document.createElement("div");
    actions.className = "actions";
    const show = () => {
      busy(`Downloading ${item.name} to show it…`);
      invoke("store_try", { id: item.id })
        .then((spec) => {
          previewSpec = spec;
          sendPreview();
          byId("character_about").textContent = `${item.name}, from the store. Not added yet.`;
          storeStatus.textContent = `Showing ${item.name} above.`;
        })
        .catch((error) => storeFailed(`${item.name} cannot be shown yet. ${error}`, show))
        .finally(openStore.refresh);
    };
    actions.append(storeButton("Show", show));
    if (item.state !== "added") {
      const update = item.state === "update";
      const add = () => {
        busy(`${update ? "Updating" : "Adding"} ${item.name}…`);
        invoke("store_add", { id: item.id })
          .then((list) => {
            refilled(list, item.id);
            storeStatus.textContent = `${item.name} is added and picked above. Save to use it.`;
            item.state = "added";
          })
          .catch((error) => storeFailed(`${item.name} was not ${update ? "updated" : "added"}. ${error}`, add))
          .finally(openStore.refresh);
      };
      actions.append(storeButton(update ? "Update" : "Add", add));
    }
    if (item.state !== "new") {
      actions.append(
        storeButton("Remove", () => {
          busy(`Removing ${item.name}…`);
          invoke("store_remove", { id: item.id })
            .then((list) => {
              refilled(list, null);
              storeStatus.textContent = `${item.name} was removed.`;
              item.state = "new";
            })
            .catch((error) => (storeStatus.textContent = String(error)))
            .finally(openStore.refresh);
        }),
      );
    }
    text.append(name, about, by, actions);
    li.append(text);
    return li;
  }

  // The list grows with the store, so it shows a page at a time, in the
  // order picked, narrowed by what is typed in Find.
  const STORE_PAGE_SIZE = 6;
  let storePage = null;
  let storeShown = STORE_PAGE_SIZE;
  const storeMore = byId("store_more");
  const storeFind = byId("store_find");
  const storeSort = byId("store_sort");

  function storeOrdered() {
    const words = storeFind.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const found = storePage.items.filter((item) => {
      const text = `${item.name} ${item.description} ${item.author}`.toLowerCase();
      return words.every((word) => text.includes(word));
    });
    const byName = (a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
    if (storeSort.value === "name") return found.sort(byName);
    // Featured first, then the most votes; the order comes worked out
    // with the list.
    if (storeSort.value === "popular") return found.sort((a, b) => a.popular - b.popular);
    // Newest first; packs without a day go last, by name.
    return found.sort((a, b) => (b.added ?? "").localeCompare(a.added ?? "") || byName(a, b));
  }

  function openStore() {
    store.hidden = false;
    busy("Asking the character store…");
    invoke("store_list")
      .then((page) => {
        storePage = page;
        storeShown = STORE_PAGE_SIZE;
        byId("store_where").textContent = `Browse them, or send in your own, at ${page.page}.`;
        byId("store_tools").hidden = page.items.length <= STORE_PAGE_SIZE;
        const left = page.skipped
          ? `${page.skipped === 1 ? "One character" : `${page.skipped} characters`} in the store need a newer AlwaysBot and are not shown.`
          : "";
        storeStatus.textContent = page.items.length === 0 && !page.skipped ? "The store has no characters yet." : left;
        if (page.earlier) storeFailed("The character store is not answering right now. This is its list from earlier.", openStore);
        openStore.refresh();
      })
      .catch((error) => {
        storeFailed(String(error), openStore);
        openStore.refresh();
      });
  }
  openStore.refresh = () => {
    if (!storePage) return;
    const ordered = storeOrdered();
    storeItems.replaceChildren(...ordered.slice(0, storeShown).map(storeItem));
    const left = ordered.length - storeShown;
    storeMore.hidden = left <= 0;
    storeMore.textContent = `Show ${Math.min(left, STORE_PAGE_SIZE)} more (${left} not shown)`;
    if (storePage.items.length > 0 && ordered.length === 0) {
      storeStatus.textContent = "No character in the store matches that.";
    } else if (storeStatus.textContent === "No character in the store matches that.") {
      storeStatus.textContent = "";
    }
  };
  storeMore.addEventListener("click", () => {
    storeShown += STORE_PAGE_SIZE;
    openStore.refresh();
  });
  const storeStartOver = () => {
    storeShown = STORE_PAGE_SIZE;
    openStore.refresh();
  };
  storeFind.addEventListener("input", storeStartOver);
  // Enter in Find must not save the settings.
  storeFind.addEventListener("keydown", (event) => {
    if (event.key === "Enter") event.preventDefault();
  });
  storeSort.addEventListener("change", storeStartOver);
  byId("store_open").addEventListener("click", openStore);
  for (const view of ["activity", "known"]) {
    byId(`trust_${view}`).addEventListener("click", async () => {
      const said = byId("trust_said");
      said.hidden = true;
      try {
        await invoke("open_trust", { view });
      } catch (error) {
        said.textContent = String(error);
        said.hidden = false;
      }
    });
  }
  byId("backup_now").addEventListener("click", async () => {
    const said = byId("backup_said");
    try {
      const made = await invoke("backup_now", { activityLog: byId("backup_activity").checked });
      said.textContent = `Saved ${made.files} files to ${made.path}. Tokens and keys were left out.`;
    } catch (error) {
      said.textContent = String(error);
    }
    said.hidden = false;
  });
  byId("restore_how").addEventListener("click", () => {
    byId("restore_said").hidden = false;
  });

  byId("direct_service").addEventListener("change", pickService);
  byId("direct_url").addEventListener("input", showService);
  byId("server_test").addEventListener("click", testServer);
  byId("symbiont_set_up").addEventListener("click", setUpSymbiont);
  // Typing the address is enough: the server's models are asked for at once.
  byId("server_url").addEventListener("change", () => {
    if (byId("server_url").value.trim()) testServer();
  });
  byId("find_models").addEventListener("click", () => {
    invoke("open_setup").catch((error) => say(String(error), true));
  });

  let lastTab = null;
  try {
    lastTab = localStorage.getItem(TAB_KEY);
  } catch {
    // As if never opened.
  }
  showTab(lastTab ?? "bot");

  // Install hints differ by system: show the ones for this one.
  const os = /Windows/.test(navigator.userAgent)
    ? "windows"
    : /Mac/.test(navigator.userAgent)
      ? "mac"
      : "linux";
  for (const hint of document.querySelectorAll("[data-os]")) {
    hint.hidden = hint.dataset.os !== os;
  }

  invoke("get_settings")
    .then(fill)
    .catch((error) => {
      say(`The settings could not be read: ${error}`, true);
      save.disabled = true;
    });
})();
