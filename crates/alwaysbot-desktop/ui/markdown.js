// A small Markdown reader for the Info Sheet. The text comes from a model,
// so it is never handed to the page as markup: every piece becomes a DOM
// node made here, with its text set as text. Headings, paragraphs, lists,
// quotes, code, rules, bold, italics, inline code and links; anything else
// shows as the plain text it is. Links, and bare web addresses in the text,
// are drawn as link-like text that reports its address (never a real
// address the window could follow); the caller decides what to do with it.

(() => {
  "use strict";

  const el = (tag, className) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    return node;
  };

  // Inline: ![caption](picture), `code`, **bold**, *italic*, [text](url).
  // Underscores are left alone: they are in too many names.
  const INLINE = /(!\[[^\]\n]*\]\([^)\s]+\))|(`[^`\n]+`)|(\*\*[^*\n]+\*\*)|(\*[^*\n]+\*)|(\[[^\]\n]+\]\([^)\s]+\))/;

  // Whether `onLink` takes this address. It may list what it takes in
  // `accepts`; other links then show their address as text.
  const opens = (onLink, url) => Boolean(onLink) && (!onLink.accepts || onLink.accepts(url));

  // A bare web address in plain text, up to a space or a quote.
  const BARE = /\bhttps?:\/\/[^\s<>"'`]+/i;

  // The address without what follows it in a sentence: closing punctuation,
  // and a closing bracket that the address did not open.
  function trimAddress(url) {
    let end = url.replace(/[.,;:!?]+$/, "");
    for (const [open, close] of [["(", ")"], ["[", "]"]]) {
      while (end.endsWith(close) && end.split(open).length <= end.split(close).length - 1) {
        end = end.slice(0, -1).replace(/[.,;:!?]+$/, "");
      }
    }
    return end;
  }

  // The site a web address leads to, or "" when it is not one.
  function siteOf(url) {
    if (!/^https?:\/\//i.test(url)) return "";
    try {
      return new URL(url).host;
    } catch {
      return "";
    }
  }

  // A link drawn as text that wraps with the line (a button would not),
  // with no address of its own for the window to follow.
  function linkButton(label, url, onLink) {
    const node = el("span", "link");
    node.setAttribute("role", "link");
    node.tabIndex = 0;
    node.textContent = label;
    node.title = url;
    const follow = (event) => {
      // A link in a bubble is not a click on the bubble.
      event.stopPropagation();
      event.preventDefault();
      onLink(url);
    };
    node.addEventListener("click", follow);
    node.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === " ") follow(event);
    });
    return node;
  }

  // Plain text, with its bare web addresses made into links where
  // `onLink` takes them.
  function plain(parent, text, onLink) {
    let rest = text;
    while (rest) {
      const m = BARE.exec(rest);
      if (!m) {
        parent.append(rest);
        break;
      }
      const url = trimAddress(m[0]);
      const before = rest.slice(0, m.index);
      if (before) parent.append(before);
      if (url.length > "https://".length && siteOf(url) && opens(onLink, url)) {
        parent.append(linkButton(url, url, onLink));
      } else {
        parent.append(url);
      }
      rest = rest.slice(m.index + url.length);
    }
  }

  function inline(parent, text, onLink) {
    let rest = text;
    while (rest) {
      const m = INLINE.exec(rest);
      if (!m) {
        plain(parent, rest, onLink);
        break;
      }
      if (m.index > 0) plain(parent, rest.slice(0, m.index), onLink);
      const [whole, picture, code, bold, italic, link] = m;
      if (picture) {
        const close = picture.indexOf("](");
        const caption = picture.slice(2, close);
        const source = picture.slice(close + 2, -1);
        const pictures = window.AlwaysBotPicture;
        parent.append(pictures ? pictures.build(source, caption) : `${caption} (${source})`);
      } else if (code) {
        const node = el("code");
        node.textContent = code.slice(1, -1);
        parent.append(node);
      } else if (bold) {
        const node = el("strong");
        inline(node, bold.slice(2, -2), onLink);
        parent.append(node);
      } else if (italic) {
        const node = el("em");
        inline(node, italic.slice(1, -1), onLink);
        parent.append(node);
      } else if (link && !opens(onLink, link.slice(link.indexOf("](") + 2, -1))) {
        // Where links cannot be opened, the address is shown as text.
        const close = link.indexOf("](");
        parent.append(`${link.slice(1, close)} (${link.slice(close + 2, -1)})`);
      } else if (link) {
        const close = link.indexOf("](");
        const label = link.slice(1, close);
        const url = link.slice(close + 2, -1);
        parent.append(linkButton(label, url, onLink));
        // Words that are not the address itself could say anything; the
        // site it really leads to is shown beside them.
        const site = siteOf(url);
        if (site && label.trim() !== url && label.trim().toLowerCase() !== site.toLowerCase()) {
          const where = el("span", "link-site");
          where.textContent = ` (${site})`;
          parent.append(where);
        }
      }
      rest = rest.slice(m.index + whole.length);
    }
  }

  // A fenced code block. Plain where `options.code` is not set (the chats);
  // on the Info Sheet colored by codecolor.js, with the language's name and
  // a Copy button that hands exactly the code to `options.code.copy`.
  function codeBlock(code, info, closed, options) {
    const pre = el("pre");
    const node = el("code");
    pre.append(node);
    const tools = options && options.code;
    const colors = window.AlwaysBotCode;
    if (!tools || !colors) {
      node.textContent = code;
      return pre;
    }
    const lang = colors.langOf(info);
    const used = colors.highlight(node, code, lang);
    if (used) node.dataset.lang = used;
    const box = el("div", "code-block");
    const head = el("div", "code-head");
    const name = el("span", "code-lang");
    name.textContent = colors.nameOf(lang || used) || "Code";
    const copy = el("button", "code-copy");
    copy.type = "button";
    copy.textContent = "Copy";
    copy.title = "Copy this code";
    copy.setAttribute("aria-label", name.textContent ? `Copy the ${name.textContent} code` : "Copy the code");
    // The block may still be streaming in; the button copies what is there.
    if (!closed) box.classList.add("open");
    copy.addEventListener("click", (event) => {
      event.stopPropagation();
      tools.copy(code, copy);
    });
    head.append(name, copy);
    box.append(head, pre);
    return box;
  }

  // Draws `text` into `root`, replacing what was there. `options.code`
  // turns on colored code blocks with Copy buttons (see `codeBlock`).
  function render(root, text, onLink, options = null) {
    root.replaceChildren();
    const lines = text.replace(/\r\n?/g, "\n").split("\n");
    let i = 0;
    let paragraph = [];
    let list = null;

    const endParagraph = () => {
      if (!paragraph.length) return;
      const p = el("p");
      inline(p, paragraph.join(" "), onLink);
      root.append(p);
      paragraph = [];
    };
    const endList = () => {
      list = null;
    };

    while (i < lines.length) {
      const line = lines[i];
      const trimmed = line.trim();

      const fence = /^(\s*)(`{3,}|~{3,})\s*([^`]*)$/.exec(line);
      if (fence) {
        endParagraph();
        endList();
        const [, indent, mark, info] = fence;
        const closing = new RegExp(`^\\s*${mark[0] === "`" ? "`" : "~"}{${mark.length},}\\s*$`);
        const code = [];
        i += 1;
        while (i < lines.length && !closing.test(lines[i])) {
          // Lines are indented as far as the fence was (inside a list).
          let piece = lines[i];
          for (let n = 0; n < indent.length && piece[0] === " "; n += 1) piece = piece.slice(1);
          code.push(piece);
          i += 1;
        }
        const closed = i < lines.length;
        i += 1;
        root.append(codeBlock(code.join("\n"), info, closed, options));
        continue;
      }
      if (!trimmed) {
        endParagraph();
        endList();
        i += 1;
        continue;
      }
      const heading = /^(#{1,6})\s+(.*)$/.exec(trimmed);
      if (heading) {
        endParagraph();
        endList();
        const level = Math.min(heading[1].length + 1, 4);
        const node = el(`h${level}`);
        inline(node, heading[2].replace(/\s+#+\s*$/, ""), onLink);
        root.append(node);
        i += 1;
        continue;
      }
      if (/^([-*_])(\s*\1){2,}$/.test(trimmed)) {
        endParagraph();
        endList();
        root.append(el("hr"));
        i += 1;
        continue;
      }
      const bullet = /^([-*+]|\d+[.)])\s+(.*)$/.exec(trimmed);
      if (bullet) {
        endParagraph();
        const ordered = /\d/.test(bullet[1]);
        const tag = ordered ? "ol" : "ul";
        if (!list || list.tagName.toLowerCase() !== tag) {
          list = el(tag);
          if (ordered) {
            const start = parseInt(bullet[1], 10);
            if (start > 1) list.start = start;
          }
          root.append(list);
        }
        const item = el("li");
        const task = /^\[([ xX])\]\s+(.*)$/.exec(bullet[2]);
        if (task) {
          item.className = task[1] === " " ? "task" : "task done";
          inline(item, task[2], onLink);
        } else {
          inline(item, bullet[2], onLink);
        }
        list.append(item);
        i += 1;
        continue;
      }
      if (trimmed.startsWith(">")) {
        endParagraph();
        endList();
        const quote = el("blockquote");
        const parts = [];
        while (i < lines.length && lines[i].trim().startsWith(">")) {
          parts.push(lines[i].trim().replace(/^>\s?/, ""));
          i += 1;
        }
        inline(quote, parts.join(" "), onLink);
        root.append(quote);
        continue;
      }
      // A line that continues a list item.
      if (list && /^\s{2,}\S/.test(line) && list.lastElementChild) {
        list.lastElementChild.append(" ");
        inline(list.lastElementChild, trimmed, onLink);
        i += 1;
        continue;
      }
      endList();
      paragraph.push(trimmed);
      i += 1;
    }
    endParagraph();
  }

  // A reply in the chat arrives a sentence at a time, its line breaks
  // gone; a sentence that starts a heading, a list item, a quote or a rule
  // starts a new line again. `add` keeps the reply's text with its node
  // and draws it again; links show their address and open nothing unless
  // `onLink` takes them (links to the user's notes, web addresses).
  const BLOCK = /^(#{1,6}\s|[-*+]\s|\d+[.)]\s|>\s|```|-{3,}$|\*{3,}$)/;
  const replies = new WeakMap();
  // `ownLine` puts the sentence on a line of its own, as for sources.
  function add(node, sentence, ownLine = false, onLink = null) {
    const before = replies.get(node);
    // After a code block, whose closing fence must stay alone on its line,
    // the reply goes on in a new paragraph.
    const afterCode = before !== undefined && /(^|\n)\s*(`{3,}|~{3,})\s*$/.test(before) && before.includes("\n");
    const gap = ownLine || afterCode ? "\n\n" : BLOCK.test(sentence) ? "\n" : " ";
    const text = before === undefined ? sentence : `${before}${gap}${sentence}`;
    replies.set(node, text);
    render(node, text, onLink);
    return text;
  }

  // Opens a link to one of the user's notes (an `obsidian://open` or
  // `file:///` address that AlwaysBot made for a source line). Rust checks
  // that it leads to a note in a connected folder before anything opens.
  function noteOpener(invoke, onError) {
    const open = (url) => invoke("open_note_link", { url }).catch((error) => onError(String(error)));
    open.accepts = (url) => /^(obsidian:\/\/open\?|file:\/\/\/)/i.test(url);
    return open;
  }

  // Opens a link from the chat: a link to one of the user's notes as
  // above, a web address (http or https, nothing else) in the default
  // browser. Rust checks the address again before handing it over.
  function linkOpener(invoke, onError) {
    const note = noteOpener(invoke, onError);
    const open = (url) => {
      if (note.accepts(url)) return note(url);
      if (!/^https?:\/\//i.test(url)) return onError("only web addresses open from here");
      return invoke("sheet_open_link", { url }).catch((error) => onError(String(error)));
    };
    open.accepts = (url) => note.accepts(url) || /^https?:\/\//i.test(url);
    return open;
  }

  // A line of plain text (a note in the chat) with its web addresses as
  // links and `commands` in backticks shown as code; nothing else in it is
  // read as Markdown.
  function linkify(parent, text, onLink) {
    const CODE = /`([^`\n]+)`/g;
    let at = 0;
    for (const m of text.matchAll(CODE)) {
      if (m.index > at) plain(parent, text.slice(at, m.index), onLink);
      const node = el("code");
      node.textContent = m[1];
      parent.append(node);
      at = m.index + m[0].length;
    }
    if (at < text.length) plain(parent, text.slice(at), onLink);
    return parent;
  }

  window.AlwaysBotMarkdown = { render, add, noteOpener, linkOpener, linkify };
})();
