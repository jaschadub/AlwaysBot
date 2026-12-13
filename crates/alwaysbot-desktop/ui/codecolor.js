// Colors for code in the Info Sheet. A small reader per language that
// splits code into pieces (comments, strings, numbers, keywords, names of
// types and functions...) and wraps each in a span with its text set as
// text, so nothing in the code is ever read as markup. It is not a parser:
// it colors what is plain to see and leaves the rest as it is. Everything
// is here; nothing loads from the network.

(() => {
  "use strict";

  const words = (text) => new Set(text.split(/\s+/).filter(Boolean));

  const C_LIKE_LITERALS = words("true false null");

  // What each language has. `line`: line comment starts; `block`: comment
  // [start, end] pairs; `strings`: quote characters; `triple`: Python-style
  // triple quotes; `keywords`, `types`, `literals`: word lists; `meta`: a
  // pattern for attributes, decorators or preprocessor lines; `vars`: a
  // pattern for variables ($NAME in shell); `caseless`: keywords in any case.
  const LANGS = {
    rust: {
      name: "Rust",
      line: ["//"],
      block: [["/*", "*/"]],
      strings: ['"'],
      chars: true,
      keywords: words(
        "as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait type union unsafe use where while yield",
      ),
      types: words(
        "bool char str u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize f32 f64 String Vec Option Result Box Rc Arc HashMap HashSet BTreeMap Path PathBuf",
      ),
      literals: words("true false None Some Ok Err"),
      meta: /#!?\[[^\]\n]*\]/y,
      macros: true,
      capsTypes: true,
    },
    javascript: {
      name: "JavaScript",
      line: ["//"],
      block: [["/*", "*/"]],
      strings: ['"', "'", "`"],
      keywords: words(
        "async await break case catch class const continue debugger default delete do else export extends finally for from function if import in instanceof let new of return static super switch this throw try typeof var void while with yield",
      ),
      types: words("Array Boolean Date Error JSON Map Math Number Object Promise RegExp Set String Symbol console document window"),
      literals: words("true false null undefined NaN Infinity"),
      capsTypes: true,
    },
    typescript: {
      name: "TypeScript",
      base: "javascript",
      keywords: words(
        "abstract as async await break case catch class const continue declare default delete do else enum export extends finally for from function if implements import in instanceof interface keyof let namespace new of private protected public readonly return satisfies static super switch this throw try type typeof var void while yield",
      ),
      types: words(
        "any boolean never number object string symbol unknown void Array Date Error Map Promise Record Partial Readonly Set console",
      ),
    },
    python: {
      name: "Python",
      line: ["#"],
      strings: ['"', "'"],
      triple: true,
      prefixes: /[rbfuRBFU]{1,2}(?=["'])/y,
      keywords: words(
        "and as assert async await break class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return try while with yield case",
      ),
      types: words("bool bytes dict float int list object set str tuple type print len range open self cls"),
      literals: words("True False None"),
      meta: /@[A-Za-z_][\w.]*/y,
      capsTypes: true,
    },
    shell: {
      name: "Shell",
      line: ["#"],
      lineNeedsSpace: true,
      strings: ['"', "'"],
      keywords: words(
        "if then else elif fi for while until do done case esac in function return local export readonly unset set source alias exit break continue sudo",
      ),
      types: words("echo printf cd ls cat grep sed awk find chmod chown mkdir rm cp mv curl wget git apt dnf pacman brew systemctl"),
      literals: words("true false"),
      vars: /\$(\{[^}\n]*\}|\w+|[@*#?$!0-9])/y,
      flags: true,
    },
    powershell: {
      name: "PowerShell",
      line: ["#"],
      block: [["<#", "#>"]],
      strings: ['"', "'"],
      caseless: true,
      keywords: words("begin break catch continue do else elseif end exit filter finally for foreach function if in param process return switch throw trap try until while"),
      literals: words("$true $false $null"),
      vars: /\$(\{[^}\n]*\}|[\w:]+)/y,
      flags: true,
    },
    json: {
      name: "JSON",
      strings: ['"'],
      literals: words("true false null"),
      keys: /"(?:[^"\\\n]|\\.)*"(?=\s*:)/y,
    },
    toml: {
      name: "TOML",
      line: ["#"],
      strings: ['"', "'"],
      tripleBoth: true,
      literals: words("true false"),
      section: /^\s*\[\[?[^\]\n]*\]\]?/,
      keys: /^\s*[\w.\-"']+(?=\s*=)/,
    },
    ini: {
      name: "INI",
      line: [";", "#"],
      strings: ['"'],
      literals: words("true false yes no on off"),
      section: /^\s*\[[^\]\n]*\]/,
      keys: /^\s*[\w.\-]+(?=\s*[=:])/,
    },
    yaml: {
      name: "YAML",
      line: ["#"],
      lineNeedsSpace: true,
      strings: ['"', "'"],
      literals: words("true false null yes no on off ~"),
      keys: /^\s*(?:-\s+)?[\w.\-"' ]+?(?=\s*:(\s|$))/,
      meta: /^---$|^\.\.\.$|&\w+|\*\w+|!\w+/y,
    },
    go: {
      name: "Go",
      line: ["//"],
      block: [["/*", "*/"]],
      strings: ['"', "`"],
      chars: true,
      keywords: words(
        "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var",
      ),
      types: words("bool byte complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string uint uint8 uint16 uint32 uint64 uintptr any"),
      literals: words("true false nil iota"),
    },
    c: {
      name: "C",
      line: ["//"],
      block: [["/*", "*/"]],
      strings: ['"'],
      chars: true,
      keywords: words(
        "auto break case const continue default do else enum extern for goto if inline register restrict return sizeof static struct switch typedef union volatile while",
      ),
      types: words("char double float int long short signed unsigned void bool size_t uint8_t uint16_t uint32_t uint64_t int8_t int16_t int32_t int64_t FILE"),
      literals: words("true false NULL"),
      meta: /^\s*#\s*\w+[^\n]*/y,
      metaAtLineStart: true,
    },
    cpp: {
      name: "C++",
      base: "c",
      keywords: words(
        "alignas auto break case catch class const constexpr continue default delete do else enum explicit export extern for friend goto if inline mutable namespace new noexcept operator override private protected public return sizeof static struct switch template this throw try typedef typename union using virtual volatile while",
      ),
      types: words("bool char double float int long short signed unsigned void size_t std string vector map unique_ptr shared_ptr"),
      literals: words("true false nullptr NULL"),
      capsTypes: true,
    },
    java: {
      name: "Java",
      line: ["//"],
      block: [["/*", "*/"]],
      strings: ['"'],
      chars: true,
      keywords: words(
        "abstract assert break case catch class const continue default do else enum extends final finally for if implements import instanceof interface native new package private protected public record return static super switch synchronized this throw throws try var void volatile while",
      ),
      types: words("boolean byte char double float int long short String Object List Map"),
      literals: words("true false null"),
      meta: /@[A-Za-z_]\w*/y,
      capsTypes: true,
    },
    kotlin: {
      name: "Kotlin",
      base: "java",
      keywords: words(
        "as break class continue do else false for fun if in interface is null object package return super this throw true try typealias val var when while data sealed open override private public internal companion import",
      ),
    },
    csharp: {
      name: "C#",
      base: "java",
      keywords: words(
        "abstract as async await base break case catch class const continue default delegate do else enum event explicit extern finally fixed for foreach goto if implicit in interface internal is lock namespace new operator out override params private protected public readonly ref return sealed sizeof static struct switch this throw try typeof using var virtual void volatile while",
      ),
      types: words("bool byte char decimal double float int long object sbyte short string uint ulong ushort"),
      meta: /\[[A-Z]\w*(\([^)\n]*\))?\]/y,
    },
    swift: {
      name: "Swift",
      line: ["//"],
      block: [["/*", "*/"]],
      strings: ['"'],
      keywords: words(
        "as associatedtype break case catch class continue default defer do else enum extension fallthrough for func guard if import in init inout internal is let operator private protocol public repeat return self static struct subscript super switch throw throws try var where while async await",
      ),
      types: words("Any Bool Character Double Float Int String Array Dictionary Optional"),
      literals: words("true false nil"),
      meta: /@\w+/y,
      capsTypes: true,
    },
    ruby: {
      name: "Ruby",
      line: ["#"],
      strings: ['"', "'"],
      keywords: words(
        "alias and begin break case class def defined? do else elsif end ensure for if in module next not or redo rescue retry return self super then undef unless until when while yield require puts attr_accessor attr_reader",
      ),
      literals: words("true false nil"),
      vars: /[@$:][A-Za-z_]\w*/y,
      capsTypes: true,
    },
    php: {
      name: "PHP",
      line: ["//", "#"],
      block: [["/*", "*/"]],
      strings: ['"', "'"],
      caseless: true,
      keywords: words(
        "abstract and array as break case catch class const continue declare default do echo else elseif empty endif extends final finally fn for foreach function global if implements include interface isset match namespace new or private protected public require return static switch throw trait try use var while yield",
      ),
      literals: words("true false null"),
      vars: /\$\w+/y,
    },
    lua: {
      name: "Lua",
      line: ["--"],
      block: [["--[[", "]]"]],
      strings: ['"', "'"],
      keywords: words("and break do else elseif end for function goto if in local not or repeat return then until while"),
      literals: words("true false nil"),
    },
    sql: {
      name: "SQL",
      line: ["--"],
      block: [["/*", "*/"]],
      strings: ["'", '"'],
      caseless: true,
      keywords: words(
        "add all alter and as asc begin between by case check column commit constraint create cross database default delete desc distinct drop else end exists foreign from full group having if in index inner insert into is join key left like limit not null offset on or order outer primary references returning right rollback select set table then transaction union unique update values view when where with",
      ),
      types: words("int integer bigint smallint text varchar char boolean date timestamp real float double numeric blob serial uuid json jsonb"),
      literals: words("true false null"),
    },
    css: {
      name: "CSS",
      block: [["/*", "*/"]],
      strings: ['"', "'"],
      css: true,
    },
    html: {
      name: "HTML",
      markup: true,
    },
    xml: {
      name: "XML",
      markup: true,
    },
    diff: {
      name: "Diff",
      diff: true,
    },
    dockerfile: {
      name: "Dockerfile",
      line: ["#"],
      strings: ['"', "'"],
      caseless: true,
      keywords: words("from as run cmd label expose env add copy entrypoint volume user workdir arg onbuild stopsignal healthcheck shell"),
      vars: /\$(\{[^}\n]*\}|\w+)/y,
      flags: true,
    },
    makefile: {
      name: "Makefile",
      line: ["#"],
      strings: ['"', "'"],
      keywords: words("ifeq ifneq ifdef ifndef else endif include define endef export override"),
      vars: /\$(\([^)\n]*\)|\{[^}\n]*\}|[@<^*?%])/y,
      keys: /^[\w.\-/ %]+(?=\s*::?(\s|$))/,
    },
  };

  // Other names a fence may give.
  const ALIASES = {
    rs: "rust",
    js: "javascript",
    jsx: "javascript",
    mjs: "javascript",
    cjs: "javascript",
    node: "javascript",
    ts: "typescript",
    tsx: "typescript",
    py: "python",
    python3: "python",
    py3: "python",
    sh: "shell",
    bash: "shell",
    zsh: "shell",
    fish: "shell",
    console: "shell",
    shellsession: "shell",
    terminal: "shell",
    ps: "powershell",
    ps1: "powershell",
    pwsh: "powershell",
    jsonc: "json",
    json5: "json",
    yml: "yaml",
    golang: "go",
    h: "c",
    "c++": "cpp",
    cc: "cpp",
    cxx: "cpp",
    hpp: "cpp",
    kt: "kotlin",
    kts: "kotlin",
    cs: "csharp",
    "c#": "csharp",
    rb: "ruby",
    htm: "html",
    svg: "xml",
    vue: "html",
    patch: "diff",
    docker: "dockerfile",
    make: "makefile",
    mk: "makefile",
    conf: "ini",
    cfg: "ini",
    properties: "ini",
    env: "ini",
    dotenv: "ini",
    postgres: "sql",
    postgresql: "sql",
    mysql: "sql",
    sqlite: "sql",
    scss: "css",
    less: "css",
  };

  // The language spec for a fence's word, with `base` filled in.
  function spec(lang) {
    const key = ALIASES[lang] || lang;
    const own = LANGS[key];
    if (!own) return null;
    return own.base ? { ...LANGS[own.base], ...own } : own;
  }

  // The fence's first word, lower case; "" when there is none.
  function langOf(info) {
    const word = String(info || "")
      .trim()
      .split(/[\s{,]/)[0]
      .replace(/^\./, "")
      .toLowerCase();
    return /^[\w#+.\-]{1,24}$/.test(word) ? word : "";
  }

  // The name to show above a block: the language's own name, the fence's
  // word for languages without colors, or "" for none.
  function nameOf(lang) {
    if (!lang) return "";
    if (lang === "text" || lang === "plain" || lang === "plaintext" || lang === "txt") return "";
    return spec(lang)?.name || lang;
  }

  // A block with no language word that looks like JSON is colored as JSON;
  // anything else is left plain.
  function guess(code) {
    const start = code.trimStart()[0];
    if (start !== "{" && start !== "[") return "";
    try {
      JSON.parse(code);
      return "json";
    } catch {
      return "";
    }
  }

  const span = (kind, text) => {
    const node = document.createElement("span");
    node.className = `tok-${kind}`;
    node.textContent = text;
    return node;
  };

  // A sticky pattern tried at `at`; the match or null.
  function at(pattern, text, index) {
    pattern.lastIndex = index;
    const m = pattern.exec(text);
    return m && m.index === index ? m[0] : null;
  }

  const NUMBER = /(?:0[xX][\da-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)[a-zA-Z_]*\d*/y;
  const WORD = /[A-Za-z_$][\w$]*[?!]?/y;
  const FLAG = /--?[A-Za-z][\w-]*/y;

  // The end of a quoted string that starts at `start`, honoring backslash
  // escapes; strings stop at the line end unless `multi`.
  function stringEnd(text, start, quote, multi) {
    let i = start + quote.length;
    while (i < text.length) {
      if (text.startsWith(quote, i)) return i + quote.length;
      const ch = text[i];
      if (ch === "\\" && quote !== "'''" && i + 1 < text.length) {
        i += 2;
        continue;
      }
      if (ch === "\n" && !multi) return i;
      i += 1;
    }
    return text.length;
  }

  // Code split into [kind, text] pieces; kind "" is plain.
  function tokens(code, s) {
    if (s.diff) return diffTokens(code);
    if (s.markup) return markupTokens(code);
    const out = [];
    let plain = "";
    const push = (kind, text) => {
      if (!kind) {
        plain += text;
        return;
      }
      if (plain) out.push(["", plain]);
      plain = "";
      out.push([kind, text]);
    };
    const kw = (word) => (s.caseless ? word.toLowerCase() : word);
    let i = 0;
    let lineStart = true;
    let prevWord = "";
    let prevSignificant = "";
    let cssBrace = 0;
    while (i < code.length) {
      const ch = code[i];
      // Things that only count at the start of a line.
      if (lineStart) {
        const rest = code.slice(i, code.indexOf("\n", i) === -1 ? code.length : code.indexOf("\n", i));
        let m;
        if (s.section && (m = s.section.exec(rest))) {
          push("section", m[0]);
          i += m[0].length;
          lineStart = false;
          continue;
        }
        if (s.keys && !(s.keys instanceof RegExp && s.keys.sticky) && (m = s.keys.exec(rest))) {
          push("key", m[0]);
          i += m[0].length;
          lineStart = false;
          continue;
        }
        if (s.metaAtLineStart && (m = at(s.meta, code, i))) {
          push("meta", m);
          i += m.length;
          continue;
        }
      }
      if (ch === "\n") {
        push("", ch);
        i += 1;
        lineStart = true;
        continue;
      }
      if (ch === " " || ch === "\t" || ch === "\r") {
        push("", ch);
        i += 1;
        continue;
      }
      lineStart = false;
      // Comments.
      const block = (s.block || []).find(([open]) => code.startsWith(open, i));
      if (block) {
        const close = code.indexOf(block[1], i + block[0].length);
        const end = close === -1 ? code.length : close + block[1].length;
        push("comment", code.slice(i, end));
        i = end;
        continue;
      }
      const line = (s.line || []).find((open) => code.startsWith(open, i));
      if (line && (!s.lineNeedsSpace || i === 0 || /\s/.test(code[i - 1]))) {
        const nl = code.indexOf("\n", i);
        const end = nl === -1 ? code.length : nl;
        push("comment", code.slice(i, end));
        i = end;
        continue;
      }
      // Meta: attributes, decorators, anchors.
      if (s.meta && !s.metaAtLineStart) {
        const m = at(s.meta, code, i);
        if (m) {
          push("meta", m);
          i += m.length;
          continue;
        }
      }
      // Strings, with their prefixes.
      let prefix = s.prefixes ? at(s.prefixes, code, i) : null;
      const q = code[i + (prefix ? prefix.length : 0)];
      if ((s.strings || []).includes(q) || (s.chars && q === "'")) {
        const from = i + (prefix ? prefix.length : 0);
        // A Rust lifetime ('a) or Go/C char ('x').
        if (s.chars && q === "'") {
          const ch2 = at(/'(?:\\.[^']*|[^'\\\n])'/y, code, from);
          if (ch2) {
            push("string", (prefix || "") + ch2);
            i = from + ch2.length;
            continue;
          }
          if (!(s.strings || []).includes("'")) {
            const life = at(/'[A-Za-z_]\w*/y, code, from);
            if (life) {
              push("meta", life);
              i = from + life.length;
              continue;
            }
          }
        }
        if ((s.strings || []).includes(q)) {
          const triple = (s.triple || s.tripleBoth) && code.startsWith(q.repeat(3), from);
          const quote = triple ? q.repeat(3) : q;
          const multi = triple || q === "`";
          const end = stringEnd(code, from, quote, multi);
          const text = code.slice(i, end);
          // A JSON key is a string followed by a colon.
          if (s.keys && s.keys.sticky && at(s.keys, code, i)) push("key", text);
          else push("string", text);
          i = end;
          continue;
        }
      }
      // Shell and Ruby variables.
      if (s.vars) {
        const m = at(s.vars, code, i);
        if (m) {
          push(s.literals?.has(kw(m)) ? "literal" : "var", m);
          i += m.length;
          continue;
        }
      }
      // Numbers, when not inside a name.
      if (/\d/.test(ch) && !/[\w$]/.test(code[i - 1] || "")) {
        const m = at(NUMBER, code, i);
        if (m) {
          push("number", m);
          i += m.length;
          continue;
        }
      }
      // CSS: at-rules, colors, properties, selectors.
      if (s.css) {
        if (ch === "{") cssBrace += 1;
        if (ch === "}") cssBrace = Math.max(0, cssBrace - 1);
        const m =
          at(/@[\w-]+/y, code, i) ||
          at(/#[\da-fA-F]{3,8}\b/y, code, i) ||
          at(/--?[A-Za-z][\w-]*(?=\s*:)/y, code, i) ||
          at(/[A-Za-z][\w-]*(?=\s*:[^:])/y, code, i);
        if (m) {
          const kind = m[0] === "@" ? "keyword" : m[0] === "#" ? "number" : cssBrace > 0 ? "key" : "tag";
          push(kind, m);
          i += m.length;
          continue;
        }
        if (cssBrace === 0) {
          const sel = at(/[.#]?[A-Za-z][\w-]*/y, code, i);
          if (sel) {
            push("tag", sel);
            i += sel.length;
            continue;
          }
        }
      }
      // Command-line flags (after a space).
      if (s.flags && ch === "-" && /\s/.test(code[i - 1] || " ")) {
        const m = at(FLAG, code, i);
        if (m) {
          push("attr", m);
          i += m.length;
          continue;
        }
      }
      // Words: keywords, types, literals, function names, macros.
      const word = at(WORD, code, i);
      if (word) {
        const after = code.slice(i + word.length, i + word.length + 2);
        let kind = "";
        if (s.keywords?.has(kw(word))) kind = "keyword";
        else if (s.literals?.has(kw(word))) kind = "literal";
        else if (s.types?.has(word)) kind = "type";
        else if (s.macros && after[0] === "!" && /[([{]/.test(after[1] || "")) kind = "func";
        else if (after[0] === "(" || (s.macros && after.startsWith("::<"))) kind = "func";
        else if (/^(fn|def|func|function|fun|class|struct|enum|trait|interface|type|impl)$/.test(prevWord)) kind = "type";
        else if (s.capsTypes && /^[A-Z][a-z0-9]\w*$/.test(word)) kind = "type";
        if (kind === "func" && s.macros && after[0] === "!") {
          push("func", `${word}!`);
          i += word.length + 1;
        } else {
          push(kind, word);
          i += word.length;
        }
        prevWord = word;
        prevSignificant = word;
        continue;
      }
      push("", ch);
      if (!/\s/.test(ch)) prevSignificant = ch;
      i += 1;
    }
    if (plain) out.push(["", plain]);
    void prevSignificant;
    return out;
  }

  // A diff, a line at a time.
  function diffTokens(code) {
    const out = [];
    const lines = code.split("\n");
    lines.forEach((line, n) => {
      let kind = "";
      if (/^(\+\+\+|---)(\s|$)/.test(line) || /^(diff|index) /.test(line)) kind = "meta";
      else if (line.startsWith("@@")) kind = "section";
      else if (line.startsWith("+")) kind = "add";
      else if (line.startsWith("-")) kind = "del";
      out.push([kind, line]);
      if (n < lines.length - 1) out.push(["", "\n"]);
    });
    return out;
  }

  // HTML and XML: comments, tags, attribute names and values.
  function markupTokens(code) {
    const out = [];
    const re = /<!--[\s\S]*?(?:-->|$)|<!\[CDATA\[[\s\S]*?(?:\]\]>|$)|<[!?/]?[A-Za-z][\w:.-]*|\/?>|\?>/g;
    let last = 0;
    let inTag = false;
    const text = (piece) => {
      if (!piece) return;
      if (!inTag) {
        out.push(["", piece]);
        return;
      }
      // Inside a tag: names and quoted values.
      const inner = /([A-Za-z_:][\w:.-]*)|("[^"]*"?|'[^']*'?)|([^"'A-Za-z_:]+)/g;
      let m;
      while ((m = inner.exec(piece))) {
        if (m[1]) out.push(["attr", m[1]]);
        else if (m[2]) out.push(["string", m[2]]);
        else out.push(["", m[3]]);
      }
    };
    let m;
    while ((m = re.exec(code))) {
      text(code.slice(last, m.index));
      const t = m[0];
      if (t.startsWith("<!--")) out.push(["comment", t]);
      else if (t.startsWith("<![CDATA[")) out.push(["string", t]);
      else if (t.startsWith("<")) {
        out.push(["tag", t]);
        inTag = true;
      } else {
        out.push(["tag", t]);
        inTag = false;
      }
      last = m.index + t.length;
    }
    text(code.slice(last));
    return out;
  }

  // Very long blocks are left plain: coloring them on every redraw while
  // the answer streams in would slow the sheet down.
  const MAX_COLORED = 60000;

  // Fills `node` with `code`, colored for `lang` where that is known.
  // Returns the language actually used ("" for plain).
  function highlight(node, code, lang) {
    node.replaceChildren();
    const used = lang ? ALIASES[lang] || lang : guess(code);
    const s = used ? spec(used) : null;
    if (!s || code.length > MAX_COLORED) {
      node.textContent = code;
      return "";
    }
    const frag = document.createDocumentFragment();
    for (const [kind, text] of tokens(code, s)) {
      frag.append(kind ? span(kind, text) : document.createTextNode(text));
    }
    node.append(frag);
    return used;
  }

  window.AlwaysBotCode = { highlight, langOf, nameOf };
})();
