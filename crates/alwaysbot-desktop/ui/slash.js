// The list of chat commands that opens when a message starts with "/".
// The commands come from the program (the same list /help reads), so a new
// command shows up here by itself.
//
// Up and Down pick, Tab or a click fills the command in, Enter fills it in
// and sends it once it is complete, Escape closes the list.

"use strict";

// Whether `text` is /stop (or /hush), which goes out while the bot is busy
// instead of waiting for the reply to end.
window.isStopCommand = (text) => /^\/(stop|hush)$/i.test(text.trim());

window.attachSlashCommands = ({ input, form, list, invoke }) => {
  let commands = [];
  invoke("chat_commands")
    .then((all) => {
      commands = all;
      update();
    })
    .catch((error) => console.error("chat_commands", error));

  let shown = [];
  let picked = 0;

  input.setAttribute("role", "combobox");
  input.setAttribute("aria-autocomplete", "list");
  input.setAttribute("aria-controls", list.id);
  input.setAttribute("aria-expanded", "false");
  list.setAttribute("role", "listbox");
  list.hidden = true;

  const names = (command) => [command.name, ...command.aliases];

  // Commands whose name or alias starts with the word typed so far.
  function matching(value) {
    if (!value.startsWith("/") || /\s/.test(value)) return [];
    const word = value.slice(1).toLowerCase();
    return commands.filter((command) => names(command).some((name) => name.slice(1).startsWith(word)));
  }

  // The command the box holds exactly, by name or alias, if any.
  function exact(value) {
    const word = value.trim().toLowerCase();
    return commands.find((command) => names(command).includes(word));
  }

  function render() {
    list.replaceChildren(
      ...shown.map((command, i) => {
        const item = document.createElement("li");
        item.id = `${list.id}-${i}`;
        item.setAttribute("role", "option");
        item.setAttribute("aria-selected", String(i === picked));
        const name = document.createElement("span");
        name.className = "name";
        name.textContent = command.takes ? `${command.name} ${command.takes}` : command.name;
        const what = document.createElement("span");
        what.className = "what";
        what.textContent = command.what;
        item.append(name, what);
        item.addEventListener("click", () => fill(i));
        return item;
      }),
    );
    list.hidden = shown.length === 0;
    input.setAttribute("aria-expanded", String(!list.hidden));
    if (list.hidden) input.removeAttribute("aria-activedescendant");
    else {
      input.setAttribute("aria-activedescendant", `${list.id}-${picked}`);
      list.children[picked].scrollIntoView({ block: "nearest" });
    }
  }

  function update() {
    const before = shown[picked];
    shown = matching(input.value);
    picked = Math.max(0, shown.indexOf(before));
    render();
  }

  function close() {
    shown = [];
    render();
  }

  // Puts the picked command in the box, the way typing it would.
  // A command that takes words after it gets a space to type them after.
  function fill(i) {
    input.value = shown[i].takes ? `${shown[i].name} ` : shown[i].name;
    input.dispatchEvent(new Event("input"));
    input.focus();
  }

  // Keep the focus in the message box when the list is clicked.
  list.addEventListener("mousedown", (event) => event.preventDefault());
  input.addEventListener("input", update);
  input.addEventListener("blur", close);
  form.addEventListener("submit", close);

  input.addEventListener("keydown", (event) => {
    if (shown.length === 0 || event.isComposing) return;
    switch (event.key) {
      case "ArrowDown":
      case "ArrowUp":
        picked = (picked + (event.key === "ArrowDown" ? 1 : shown.length - 1)) % shown.length;
        render();
        break;
      case "Tab":
        fill(picked);
        break;
      case "Enter":
        // A whole command (or alias) is sent as it is; a part of one is
        // filled in first, so "/" and Enter never runs /clear by accident.
        if (exact(input.value)) return;
        fill(picked);
        break;
      case "Escape":
        // Only the list closes, not the chat.
        event.stopPropagation();
        close();
        break;
      default:
        return;
    }
    event.preventDefault();
  });
};
