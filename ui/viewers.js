// File viewers and editors. Each `open*` renders into `ctx.el` and returns a
// controller:
//   {
//     canEdit,
//     save?(), destroy?(),
//     setPath?(newPath), setTheme?(theme),
//     getWordStats?(), getOutline?(), jumpToHeading?(idxOrSlug),
//     find?(query, opts), clearFind?()
//   }
//
// ctx = {
//   root, path, kind, el, theme, edit (bool), initialMode?, hasLibreOffice?,
//   autosave?, onDirty(bool), onStats?(stats), onOutlineChange?(headings),
//   onFindCount?({ current, total }), setStatus(text)
// }

import { invoke, fileUrl, dirUrl, previewUrl, NOTE_BRIDGE_URL, esc, h, debounce, extOf, baseName, icon, toast, previewVars } from "./util.js";
import { latexEditor, latexView } from "./latex.js";

const SANDBOX = "allow-scripts allow-popups allow-forms allow-modals allow-downloads";

export const EDITABLE = new Set(["markdown", "html", "text", "sheet", "latex"]);

const SYNC_ICON = `<svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>`;

let frameSeq = 0;

export async function openViewer(ctx) {
  switch (ctx.kind) {
    case "html": return ctx.edit ? htmlEditor(ctx) : htmlView(ctx);
    case "markdown": return ctx.edit ? markdownEditor(ctx) : markdownView(ctx);
    case "text": return textView(ctx);
    case "image": return imageView(ctx);
    case "pdf": return pdfView(ctx, await readBytes(ctx));
    case "latex": return ctx.edit ? latexEditor(ctx) : latexView(ctx);
    case "docx": return docxView(ctx);
    case "sheet": return sheetView(ctx);
    case "pptx": return pptxView(ctx);
    case "office": return officeView(ctx);
    default: return otherView(ctx);
  }
}

async function readBytes(ctx) {
  const buf = await invoke("read_bytes", { root: ctx.root, path: ctx.path });
  return new Uint8Array(buf);
}

function frame(src, { srcdoc } = {}) {
  const f = document.createElement("iframe");
  f.className = "note-frame";
  f.setAttribute("sandbox", SANDBOX);
  if (srcdoc != null) f.srcdoc = srcdoc;
  else f.src = src;
  return f;
}

// ------------------------------------------------------------------ Shared helpers: stats, outline, find, iframe bridge

// Word stats and the Markdown outline come from Rust (markdown::word_stats / render_full),
// so heading slugs always equal the ids in the rendered HTML.
const wordStats = (text, markdown = false) => invoke("word_stats", { text, markdown });

const IFRAME_BRIDGE_STYLE = `
mark.nd-find-hit { background: rgba(250, 204, 21, 0.38); color: inherit; border-radius: 2px; padding: 0 1px; }
mark.nd-find-hit.nd-find-active { background: #f59e0b; color: #111; }
`;

// Absolute URL: preview docs carry a <base href="notefile://..."> that would
// otherwise redirect a relative src.
const BRIDGE_URL = new URL("frame-bridge.js", import.meta.url).href;

function bridgeScriptTag(token) {
  return `<script src="${esc(BRIDGE_URL)}" data-nd-token="${esc(token)}"></script>`;
}

function buildMdDoc(body, css, theme, base, token) {
  return `<!DOCTYPE html><html data-theme="${esc(theme)}"><head><meta charset="utf-8"><base href="${esc(base)}"><style id="nd-md-css">${css}</style><style>${IFRAME_BRIDGE_STYLE}</style></head><body>${body}</body>${bridgeScriptTag(token)}</html>`;
}

function normalizeFindOpts(opts) {
  if (typeof opts === "number") {
    return { forward: opts >= 0, again: opts !== 0 };
  }
  return { forward: opts?.forward !== false, again: !!opts?.again };
}

function createDomFinder(getRoot, onCount) {
  let lastQuery = "";
  let hits = [];
  let activeIdx = -1;

  function emit() {
    const res = { current: hits.length ? activeIdx + 1 : 0, total: hits.length };
    onCount?.(res);
    return res;
  }

  function clear() {
    lastQuery = "";
    for (const m of hits) {
      if (m.parentNode) m.replaceWith(document.createTextNode(m.textContent));
    }
    hits = [];
    activeIdx = -1;
    getRoot()?.normalize?.();
    return emit();
  }

  function setActive(idx) {
    if (!hits.length) { activeIdx = -1; return; }
    if (activeIdx >= 0 && hits[activeIdx]) hits[activeIdx].classList.remove("nd-find-active");
    activeIdx = ((idx % hits.length) + hits.length) % hits.length;
    const el = hits[activeIdx];
    el.classList.add("nd-find-active");
    try { el.scrollIntoView({ behavior: "smooth", block: "center" }); } catch { /* ignore */ }
  }

  function find(query, opts) {
    const { forward, again } = normalizeFindOpts(opts);
    const q = String(query || "");
    if (!q) return clear();
    if (again && q === lastQuery && hits.length) {
      setActive(activeIdx + (forward ? 1 : -1));
      return emit();
    }
    clear();
    lastQuery = q;
    const root = getRoot();
    if (!root) return emit();
    const ql = q.toLowerCase();
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode(node) {
        const p = node.parentElement;
        if (!p) return NodeFilter.FILTER_REJECT;
        const tag = p.tagName;
        if (tag === "SCRIPT" || tag === "STYLE" || tag === "INPUT" || tag === "TEXTAREA") return NodeFilter.FILTER_REJECT;
        return node.nodeValue && node.nodeValue.toLowerCase().includes(ql) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
      },
    });
    const nodes = [];
    let n;
    while ((n = walker.nextNode())) nodes.push(n);
    for (const tn of nodes) {
      const txt = tn.nodeValue;
      const low = txt.toLowerCase();
      let pos = low.indexOf(ql);
      if (pos === -1) continue;
      const frag = document.createDocumentFragment();
      let last = 0;
      while (pos !== -1) {
        if (pos > last) frag.appendChild(document.createTextNode(txt.slice(last, pos)));
        const mk = document.createElement("mark");
        mk.className = "nd-find-hit";
        mk.textContent = txt.slice(pos, pos + q.length);
        frag.appendChild(mk);
        hits.push(mk);
        last = pos + q.length;
        pos = low.indexOf(ql, last);
      }
      if (last < txt.length) frag.appendChild(document.createTextNode(txt.slice(last)));
      tn.parentNode.replaceChild(frag, tn);
    }
    if (hits.length) setActive(forward ? 0 : hits.length - 1);
    return emit();
  }

  return { find, clear };
}

export function createTextareaFinder(ta, onCount) {
  let lastQuery = "";
  let matches = [];
  let activeIdx = -1;

  function emit() {
    const res = { current: matches.length ? activeIdx + 1 : 0, total: matches.length };
    onCount?.(res);
    return res;
  }

  function reveal(idx) {
    if (!matches.length) { activeIdx = -1; return; }
    activeIdx = ((idx % matches.length) + matches.length) % matches.length;
    const { start, end } = matches[activeIdx];
    const hadFocus = document.activeElement;
    ta.focus({ preventScroll: true });
    ta.setSelectionRange(start, end);
    // Approximate line scroll
    const before = ta.value.slice(0, start);
    const line = before.split("\n").length - 1;
    const lh = parseFloat(getComputedStyle(ta).lineHeight) || 20;
    const targetTop = Math.max(0, line * lh - ta.clientHeight * 0.35);
    ta.scrollTop = targetTop;
    if (hadFocus && hadFocus !== ta && hadFocus.focus) hadFocus.focus({ preventScroll: true });
  }

  function find(query, opts) {
    const { forward, again } = normalizeFindOpts(opts);
    const q = String(query || "");
    if (!q) { lastQuery = ""; matches = []; activeIdx = -1; return emit(); }
    if (again && q === lastQuery && matches.length) {
      reveal(activeIdx + (forward ? 1 : -1));
      return emit();
    }
    lastQuery = q;
    matches = [];
    const low = ta.value.toLowerCase();
    const ql = q.toLowerCase();
    let pos = low.indexOf(ql);
    while (pos !== -1) {
      matches.push({ start: pos, end: pos + q.length });
      pos = low.indexOf(ql, pos + Math.max(1, q.length));
    }
    if (matches.length) reveal(forward ? 0 : matches.length - 1);
    else activeIdx = -1;
    return emit();
  }

  function clear() {
    lastQuery = "";
    matches = [];
    activeIdx = -1;
    return emit();
  }

  return { find, clear };
}

// ------------------------------------------------------------------ HTML

// HTML notes are not shown via srcdoc: a srcdoc frame inherits the app CSP,
// which blocks the note's own scripts and notefile: stylesheets. Instead the
// prepared document is staged in Rust and loaded from notefile://, where it
// gets the note CSP (see protocol.rs).
function injectIntoHtml(html, base, token) {
  const headInject = `<base href="${esc(base)}"><style>${IFRAME_BRIDGE_STYLE}</style>`;
  let out = html;
  if (/<head[^>]*>/i.test(out)) out = out.replace(/<head[^>]*>/i, (m) => m + headInject);
  else out = headInject + out;
  const bridge = `<script src="${esc(NOTE_BRIDGE_URL)}" data-nd-token="${esc(token)}"></script>`;
  if (/<\/body>/i.test(out)) out = out.replace(/<\/body>/i, bridge + "</body>");
  else out += bridge;
  return out;
}

async function htmlView(ctx) {
  let currentPath = ctx.path;
  const token = `nd-${++frameSeq}`;
  const raw = await invoke("read_text", { root: ctx.root, path: currentPath });
  const base = dirUrl(ctx.root, currentPath);
  await invoke("set_preview", { token, html: injectIntoHtml(raw, base, token) });
  const pf = frame(previewUrl(token));
  ctx.el.appendChild(pf);

  const onMsg = (e) => {
    if (e.source !== pf.contentWindow) return;
    const d = e.data;
    if (!d || d.nd !== true || d.token !== token) return;
    if (d.type === "find-count") ctx.onFindCount?.({ current: d.current, total: d.total });
  };
  window.addEventListener("message", onMsg);

  const post = (msg) => {
    try { pf.contentWindow?.postMessage({ nd: true, token, ...msg }, "*"); } catch { /* ignore */ }
  };

  return {
    canEdit: true,
    setPath(newPath) {
      currentPath = newPath;
      post({ type: "base", href: dirUrl(ctx.root, currentPath) });
    },
    find(query, opts) {
      const { forward, again } = normalizeFindOpts(opts);
      post({ type: "find", query, forward, again });
    },
    clearFind() { post({ type: "clear-find" }); },
    destroy() {
      window.removeEventListener("message", onMsg);
      invoke("drop_preview", { token }).catch(() => {});
    },
  };
}

async function htmlEditor(ctx) {
  let currentPath = ctx.path;
  const text = await invoke("read_text", { root: ctx.root, path: currentPath });
  return splitEditor(ctx, text, {
    mode: "html",
    getPath: () => currentPath,
    setPath: (p) => { currentPath = p; },
    toolbar: [],
  });
}

// ------------------------------------------------------------------ Markdown

let mdCss = null;

/** `{ html, outline: [{level, text, slug, line, index}], stats: {words, chars, reading_mins} }` */
async function renderMd(text) {
  return await invoke("render_markdown_full", { text });
}

async function markdownView(ctx) {
  let currentPath = ctx.path;
  let currentTheme = ctx.theme;
  const token = `nd-${++frameSeq}`;
  const [text, css] = await Promise.all([
    invoke("read_text", { root: ctx.root, path: currentPath }),
    mdCss ?? invoke("markdown_css"),
  ]);
  mdCss = css;
  const { html: body, outline, stats } = await renderMd(text);
  ctx.onStats?.(stats);
  ctx.onOutlineChange?.(outline);

  const pf = frame(null, { srcdoc: buildMdDoc(body, mdCss, currentTheme, dirUrl(ctx.root, currentPath), token) });
  pf.addEventListener("load", () => {
    try { pf.contentWindow?.postMessage({ nd: true, token, type: "theme", theme: currentTheme, vars: previewVars() }, "*"); } catch { /* ignore */ }
  }, { once: true });
  ctx.el.appendChild(pf);

  const onMsg = (e) => {
    if (e.source !== pf.contentWindow) return;
    const d = e.data;
    if (!d || d.nd !== true || d.token !== token) return;
    if (d.type === "find-count") ctx.onFindCount?.({ current: d.current, total: d.total });
  };
  window.addEventListener("message", onMsg);

  const post = (msg) => {
    try { pf.contentWindow?.postMessage({ nd: true, token, ...msg }, "*"); } catch { /* ignore */ }
  };

  return {
    canEdit: true,
    setPath(newPath) {
      currentPath = newPath;
      post({ type: "base", href: dirUrl(ctx.root, currentPath) });
    },
    setTheme(newTheme) {
      currentTheme = newTheme;
      post({ type: "theme", theme: newTheme, vars: previewVars() });
    },
    getWordStats: () => stats,
    getOutline: () => outline,
    jumpToHeading(idxOrSlug) {
      let index = null;
      if (typeof idxOrSlug === "number") index = idxOrSlug;
      else {
        const hit = outline.find((h) => h.slug === idxOrSlug);
        if (hit) index = hit.index;
      }
      post({ type: "scroll-heading", target: idxOrSlug, index });
    },
    find(query, opts) {
      const { forward, again } = normalizeFindOpts(opts);
      post({ type: "find", query, forward, again });
    },
    clearFind() { post({ type: "clear-find" }); },
    destroy() { window.removeEventListener("message", onMsg); },
  };
}

async function markdownEditor(ctx) {
  let currentPath = ctx.path;
  const [text, css] = await Promise.all([
    invoke("read_text", { root: ctx.root, path: currentPath }),
    mdCss ?? invoke("markdown_css"),
  ]);
  mdCss = css;
  return splitEditor(ctx, text, {
    mode: "markdown",
    getPath: () => currentPath,
    setPath: (p) => { currentPath = p; },
    toolbar: MD_TOOLS,
  });
}

const MD_TOOLS = [
  { icon: "bold", title: "Bold (Ctrl+B)", key: "b", wrap: ["**", "**", "bold text"] },
  { icon: "italic", title: "Italic (Ctrl+I)", key: "i", wrap: ["*", "*", "italic text"] },
  { icon: "heading", title: "Heading", line: "## " },
  { icon: "list", title: "Bullet list", line: "- " },
  { icon: "check", title: "Task", line: "- [ ] " },
  { icon: "quote", title: "Quote", line: "> " },
  { icon: "code", title: "Code", wrap: ["`", "`", "code"] },
  { icon: "link", title: "Link (Ctrl+K)", key: "k", wrap: ["[", "](https://)", "link text"] },
];

function applyTool(ta, t) {
  const { selectionStart: s, selectionEnd: e, value: v } = ta;
  if (t.wrap) {
    const [a, b, ph] = t.wrap;
    const sel = v.slice(s, e) || ph;
    ta.setRangeText(a + sel + b, s, e, "end");
    ta.setSelectionRange(s + a.length, s + a.length + sel.length);
  } else if (t.line) {
    const ls = v.lastIndexOf("\n", s - 1) + 1;
    ta.setRangeText(t.line, ls, ls, "end");
  }
  ta.focus();
  ta.dispatchEvent(new Event("input"));
}

/** Source editor on the left, flicker-free live preview on the right with optional scroll sync. */
function splitEditor(ctx, text, { mode, getPath, setPath, toolbar }) {
  const isMd = mode === "markdown";
  const token = `nd-${++frameSeq}`;
  let currentTheme = ctx.theme;
  let scrollSync = localStorage.getItem("ndScrollSync") !== "0";
  let destroyed = false;

  const wrap = h(`<div class="split">
    <div class="split-edit">
      <div class="edit-tools">
        ${toolbar.map((t, i) => `<button class="icon-btn" data-t="${i}" title="${esc(t.title)}">${icon(t.icon)}</button>`).join("")}
        <span class="grow"></span>
        <button class="icon-btn sync-btn ${scrollSync ? "active" : ""}" data-a="sync" title="Sync scroll">${SYNC_ICON}</button>
      </div>
      <textarea class="editor" spellcheck="false"></textarea>
    </div>
    <div class="split-gutter"></div>
    <div class="split-preview"></div>
  </div>`);

  const ta = wrap.querySelector("textarea");
  const pv = wrap.querySelector(".split-preview");
  pv.style.position = "relative";
  const syncBtn = wrap.querySelector("[data-a=sync]");
  ta.value = text;
  let original = text;
  // Filled from each Rust render (render_markdown_full), which also yields the preview HTML.
  let outline = [];
  let stats = null;
  let pf = null;
  let frameReady = false;
  let pendingHtml = null;
  let suppressTaScroll = false;
  let suppressTaTimer = null;

  const post = (msg) => {
    try { pf?.contentWindow?.postMessage({ nd: true, token, ...msg }, "*"); } catch { /* ignore */ }
  };

  const ratioOfTa = () => {
    const max = Math.max(0, ta.scrollHeight - ta.clientHeight);
    return max > 0 ? ta.scrollTop / max : 0;
  };

  const onMsg = (e) => {
    if (!pf || e.source !== pf.contentWindow) return;
    const d = e.data;
    if (!d || d.nd !== true || d.token !== token) return;
    if (d.type === "scroll" && scrollSync) {
      suppressTaScroll = true;
      clearTimeout(suppressTaTimer);
      const max = Math.max(0, ta.scrollHeight - ta.clientHeight);
      ta.scrollTop = d.ratio * max;
      suppressTaTimer = setTimeout(() => { suppressTaScroll = false; }, 100);
    } else if (d.type === "find-count") {
      ctx.onFindCount?.({ current: d.current, total: d.total });
    }
  };
  window.addEventListener("message", onMsg);

  // Markdown: single persistent iframe updated via postMessage (zero flash!)
  // HTML: double-buffered iframe swap so full <head>/<style>/<script> reload with zero flash
  let renderSeq = 0;
  const updatePreview = async (forceInit = false) => {
    if (destroyed) return;
    const seq = ++renderSeq;
    const src = ta.value;
    const base = dirUrl(ctx.root, getPath());

    if (isMd) {
      const r = await renderMd(src);
      if (destroyed || seq !== renderSeq) return;
      const body = r.html;
      stats = r.stats;
      outline = r.outline;
      ctx.onStats?.(stats);
      ctx.onOutlineChange?.(outline);
      if (!pf || forceInit) {
        frameReady = false;
        pf = frame(null, { srcdoc: buildMdDoc(body, mdCss, currentTheme, base, token) });
        pf.addEventListener("load", () => {
          frameReady = true;
          post({ type: "theme", theme: currentTheme, vars: previewVars() });
          if (pendingHtml != null) {
            post({ type: "html", html: pendingHtml, scrollRatio: scrollSync ? ratioOfTa() : null });
            pendingHtml = null;
          } else if (scrollSync) {
            post({ type: "scroll-ratio", ratio: ratioOfTa() });
          }
        }, { once: true });
        pv.replaceChildren(pf);
      } else if (!frameReady) {
        pendingHtml = body;
      } else {
        post({ type: "html", html: body, scrollRatio: scrollSync ? ratioOfTa() : null });
      }
      return;
    }

    // HTML double-buffered preview
    try {
      await invoke("set_preview", { token, html: injectIntoHtml(src, base, token) });
    } catch (e) {
      ctx.setStatus?.(`Preview failed: ${e}`);
      return;
    }
    if (destroyed || seq !== renderSeq) return;
    const nf = frame(previewUrl(token, seq));
    if (!pf) {
      pf = nf;
      pv.replaceChildren(nf);
      return;
    }
    nf.style.position = "absolute";
    nf.style.inset = "0";
    nf.style.opacity = "0";
    nf.style.pointerEvents = "none";
    pv.appendChild(nf);
    nf.addEventListener("load", () => {
      if (destroyed || seq !== renderSeq) { nf.remove(); return; }
      const old = pf;
      pf = nf;
      nf.style.opacity = "";
      nf.style.pointerEvents = "";
      nf.style.position = "";
      nf.style.inset = "";
      if (scrollSync) post({ type: "scroll-ratio", ratio: ratioOfTa() });
      old.remove();
    }, { once: true });
  };

  const refresh = debounce(() => updatePreview(false), isMd ? 150 : 280);

  ta.addEventListener("scroll", () => {
    if (!scrollSync || suppressTaScroll) return;
    post({ type: "scroll-ratio", ratio: ratioOfTa() });
  }, { passive: true });

  ta.addEventListener("input", () => {
    ctx.onDirty(ta.value !== original);
    refresh();
  });
  ta.addEventListener("keydown", (e) => {
    if (e.key === "Tab") {
      e.preventDefault();
      ta.setRangeText("  ", ta.selectionStart, ta.selectionEnd, "end");
      ta.dispatchEvent(new Event("input"));
    } else if ((e.ctrlKey || e.metaKey) && !e.shiftKey) {
      const t = toolbar.find((t) => t.key === e.key.toLowerCase());
      if (t) { e.preventDefault(); e.stopPropagation(); applyTool(ta, t); }
    }
  });

  wrap.querySelectorAll("[data-t]").forEach((b) => b.addEventListener("click", () => applyTool(ta, toolbar[+b.dataset.t])));
  syncBtn.onclick = () => {
    scrollSync = !scrollSync;
    localStorage.setItem("ndScrollSync", scrollSync ? "1" : "0");
    syncBtn.classList.toggle("active", scrollSync);
    if (scrollSync) post({ type: "scroll-ratio", ratio: ratioOfTa() });
  };

  dragGutter(wrap);
  ctx.el.appendChild(wrap);
  updatePreview(true);
  setTimeout(() => ta.focus(), 0);

  const taFinder = createTextareaFinder(ta, ctx.onFindCount);

  return {
    canEdit: true,
    setPath(newPath) {
      setPath(newPath);
      post({ type: "base", href: dirUrl(ctx.root, newPath) });
    },
    setTheme(newTheme) {
      currentTheme = newTheme;
      if (isMd) post({ type: "theme", theme: newTheme, vars: previewVars() });
    },
    getWordStats: () => (isMd ? stats : null),
    getOutline: () => (isMd ? outline : []),
    jumpToHeading(idxOrSlug) {
      if (!isMd) return;
      const hit = typeof idxOrSlug === "number"
        ? outline[idxOrSlug]
        : outline.find((h) => h.slug === idxOrSlug);
      if (hit) {
        // Scroll textarea to heading line
        const lh = parseFloat(getComputedStyle(ta).lineHeight) || 22;
        suppressTaScroll = true;
        clearTimeout(suppressTaTimer);
        ta.scrollTop = Math.max(0, hit.line * lh - 24);
        suppressTaTimer = setTimeout(() => { suppressTaScroll = false; }, 100);
        post({ type: "scroll-heading", target: hit.slug, index: hit.index });
      }
    },
    find(query, opts) {
      return taFinder.find(query, opts);
    },
    clearFind() {
      return taFinder.clear();
    },
    async save() {
      const content = ta.value;
      await invoke("write_text", { root: ctx.root, path: getPath(), content });
      original = content;
      ctx.onDirty(ta.value !== original);
    },
    destroy() {
      destroyed = true;
      clearTimeout(suppressTaTimer);
      window.removeEventListener("message", onMsg);
      if (!isMd) invoke("drop_preview", { token }).catch(() => {});
    },
  };
}

export function dragGutter(wrap) {
  const g = wrap.querySelector(".split-gutter");
  g.addEventListener("pointerdown", (e) => {
    g.setPointerCapture(e.pointerId);
    const r = wrap.getBoundingClientRect();
    wrap.classList.add("dragging");
    const move = (ev) => {
      const pct = Math.min(80, Math.max(20, ((ev.clientX - r.left) / r.width) * 100));
      wrap.style.gridTemplateColumns = `${pct}% 6px 1fr`;
    };
    const up = () => { wrap.classList.remove("dragging"); g.removeEventListener("pointermove", move); };
    g.addEventListener("pointermove", move);
    g.addEventListener("pointerup", up, { once: true });
  });
}

// ------------------------------------------------------------------ Text & Code (with Rust syntect highlighting)

const CODE_EXTS = new Set([
  "rs", "py", "js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx",
  "json", "jsonc", "toml", "yaml", "yml", "xml", "sql",
  "sh", "bash", "zsh", "fish", "ps1", "bat", "cmd",
  "c", "h", "cpp", "cc", "cxx", "hpp", "cs", "go", "java", "kt", "kts",
  "swift", "rb", "php", "lua", "r", "scala", "zig", "nim", "ex", "exs",
  "erl", "hs", "ml", "clj", "dart", "vue", "svelte",
  "css", "scss", "sass", "less", "html", "htm", "svg",
  "ini", "cfg", "conf", "env", "cmake", "graphql", "proto", "diff", "patch", "tex", "vim", "awk", "sed",
]);
const CODE_NAMES = new Set(["makefile", "dockerfile", "cmakelists.txt", "cargo.lock", "gemfile", "rakefile", ".gitignore", ".env", ".editorconfig"]);

function isCodeFile(path) {
  const ext = extOf(path);
  if (CODE_EXTS.has(ext)) return true;
  return CODE_NAMES.has(baseName(path).toLowerCase());
}

async function renderHighlightedCode(path, text, theme) {
  return await invoke("highlight_code", { path, text, theme });
}

async function textView(ctx) {
  let currentPath = ctx.path;
  let currentTheme = ctx.theme;
  const text = await invoke("read_text", { root: ctx.root, path: currentPath });
  let stats = null;
  let statsSeq = 0;
  const refreshStats = async (src) => {
    const seq = ++statsSeq;
    try {
      const s = await wordStats(src, false);
      if (seq === statsSeq) { stats = s; ctx.onStats?.(s); }
    } catch { /* ignore */ }
  };
  refreshStats(text);

  if (!ctx.edit) {
    const host = h(`<div class="text-view-host"></div>`);
    const renderView = async () => {
      if (isCodeFile(currentPath)) {
        try {
          const html = await renderHighlightedCode(currentPath, text, currentTheme);
          if (html) {
            host.innerHTML = `<div class="code-view">${html}</div>`;
            return;
          }
        } catch { /* fallback to plain text below */ }
      }
      const pre = h(`<pre class="text-view"></pre>`);
      pre.textContent = text;
      host.replaceChildren(pre);
    };
    await renderView();
    ctx.el.appendChild(host);
    const finder = createDomFinder(() => host, ctx.onFindCount);
    return {
      canEdit: true,
      setPath(newPath) {
        const wasCode = isCodeFile(currentPath);
        currentPath = newPath;
        if (wasCode !== isCodeFile(newPath) || isCodeFile(newPath)) {
          finder.clear();
          renderView();
        }
      },
      async setTheme(newTheme) {
        currentTheme = newTheme;
        finder.clear();
        await renderView();
      },
      getWordStats: () => stats,
      find: (q, opts) => finder.find(q, opts),
      clearFind: () => finder.clear(),
    };
  }

  const ta = h(`<textarea class="editor full" spellcheck="false"></textarea>`);
  ta.value = text;
  let original = text;
  const emitStats = debounce(() => refreshStats(ta.value), 180);
  ta.addEventListener("input", () => {
    ctx.onDirty(ta.value !== original);
    emitStats();
  });
  ta.addEventListener("keydown", (e) => {
    if (e.key === "Tab") { e.preventDefault(); ta.setRangeText("  ", ta.selectionStart, ta.selectionEnd, "end"); ta.dispatchEvent(new Event("input")); }
  });
  ctx.el.appendChild(ta);
  setTimeout(() => ta.focus(), 0);
  const taFinder = createTextareaFinder(ta, ctx.onFindCount);

  return {
    canEdit: true,
    setPath(newPath) { currentPath = newPath; },
    getWordStats: () => stats,
    find: (q, opts) => taFinder.find(q, opts),
    clearFind: () => taFinder.clear(),
    async save() {
      const content = ta.value;
      await invoke("write_text", { root: ctx.root, path: currentPath, content });
      original = content;
      ctx.onDirty(ta.value !== original);
    },
  };
}

// ------------------------------------------------------------------ Image

function imageView(ctx) {
  let currentPath = ctx.path;
  const wrap = h(`<div class="image-view fit"><img alt=""></div>`);
  const img = wrap.querySelector("img");
  img.src = fileUrl(ctx.root, currentPath) + `?t=${Date.now()}`;
  img.addEventListener("click", () => wrap.classList.toggle("fit"));
  img.addEventListener("load", () => ctx.setStatus(`${img.naturalWidth} × ${img.naturalHeight}px — click to toggle actual size`));
  ctx.el.appendChild(wrap);
  return {
    canEdit: false,
    setPath(newPath) { currentPath = newPath; },
  };
}

// ------------------------------------------------------------------ PDF (pdf.js)

let pdfMods = null;
async function loadPdfJs() {
  if (pdfMods) return pdfMods;
  const lib = await import("./vendor/pdfjs/pdf.min.mjs");
  lib.GlobalWorkerOptions.workerSrc = new URL("./vendor/pdfjs/pdf.worker.min.mjs", import.meta.url).href;
  globalThis.pdfjsLib = lib; // required by pdf_viewer.mjs
  const viewer = await import("./vendor/pdfjs/pdf_viewer.mjs");
  pdfMods = { lib, viewer };
  return pdfMods;
}

/**
 * PDF viewer. `data` may be null (shows a placeholder until `reload(bytes)`).
 * Options: `mount` (element to attach to, default ctx.el), `compact` (hide the find box).
 * `reload(bytes)` renders the new document behind the current one and swaps
 * when it's drawn, keeping zoom and scroll position (used by the LaTeX preview).
 */
export async function pdfView(ctx, data, note = "", { mount = ctx.el, compact = false } = {}) {
  const { lib, viewer: V } = await loadPdfJs();
  const wrap = h(`<div class="pdf-wrap">
    <div class="sub-toolbar">
      ${note ? `<span class="note-badge">${esc(note)}</span>` : ""}
      <button class="icon-btn" data-a="prev" title="Previous page">‹</button>
      <span class="pager"><input class="page-input" value="1"> / <span class="page-count">–</span></span>
      <button class="icon-btn" data-a="next" title="Next page">›</button>
      <span class="sep"></span>
      <button class="icon-btn" data-a="out" title="Zoom out (Ctrl -)">${icon("zoomOut")}</button>
      <select class="zoom">
        <option value="page-width">Fit width</option><option value="page-fit">Fit page</option><option value="auto">Auto</option>
        <option value="0.75">75%</option><option value="1">100%</option><option value="1.25">125%</option><option value="1.5">150%</option><option value="2">200%</option>
      </select>
      <button class="icon-btn" data-a="in" title="Zoom in (Ctrl +)">${icon("zoomIn")}</button>
      <span class="grow"></span>
      <span class="pdf-extra"></span>
      <span class="find-box" ${compact ? "hidden" : ""}>
        <input class="find" placeholder="Find in document" spellcheck="false">
        <button class="icon-btn small" data-a="find-prev" title="Previous match (Shift+Enter)">‹</button>
        <button class="icon-btn small" data-a="find-next" title="Next match (Enter)">›</button>
        <button class="icon-btn small" data-a="find-clear" title="Clear find">×</button>
        <span class="find-count"></span>
      </span>
    </div>
    <div class="pdf-area"><div class="pdf-placeholder empty-state"><p class="muted"></p></div></div>
  </div>`);
  mount.appendChild(wrap);
  const area = wrap.querySelector(".pdf-area");
  const placeholder = wrap.querySelector(".pdf-placeholder");
  const pageInput = wrap.querySelector(".page-input");
  const pageCount = wrap.querySelector(".page-count");
  const zoomSel = wrap.querySelector(".zoom");
  const findCount = wrap.querySelector(".find-count");
  const find = wrap.querySelector(".find");
  const base = new URL("./vendor/pdfjs/", import.meta.url).href;
  let cur = null; // { container, eventBus, linkService, findController, pdfViewer, doc }
  let reloadSeq = 0;
  let destroyed = false;

  const showScale = (e) => {
    const v = e.presetValue || String(Math.round(e.scale * 100) / 100);
    if (![...zoomSel.options].some((o) => o.value === v)) {
      zoomSel.querySelector(".custom")?.remove();
      zoomSel.appendChild(h(`<option class="custom" value="${v}">${Math.round(e.scale * 100)}%</option>`));
    }
    zoomSel.value = v;
  };

  function makeBundle() {
    const container = h(`<div class="pdf-container"><div class="pdfViewer"></div></div>`);
    area.appendChild(container);
    const eventBus = new V.EventBus();
    const linkService = new V.PDFLinkService({ eventBus, externalLinkTarget: V.LinkTarget.BLANK });
    const findController = new V.PDFFindController({ eventBus, linkService });
    const pdfViewer = new V.PDFViewer({ container, eventBus, linkService, findController, removePageBorders: false });
    linkService.setViewer(pdfViewer);
    const b = { container, eventBus, linkService, findController, pdfViewer, doc: null, scaleValue: null, scroll: null, ready: null };
    eventBus.on("pagesinit", () => {
      pdfViewer.currentScaleValue = b.scaleValue || "page-width";
      if (b.scroll) {
        container.scrollTop = b.scroll.top;
        container.scrollLeft = b.scroll.left;
      }
      b.ready?.();
    });
    eventBus.on("pagechanging", (e) => { if (cur === b) pageInput.value = e.pageNumber; });
    eventBus.on("scalechanging", (e) => { if (cur === b) showScale(e); });
    eventBus.on("updatefindmatchescount", ({ matchesCount }) => {
      if (cur !== b) return;
      const total = matchesCount.total || 0;
      const current = matchesCount.current || 0;
      findCount.textContent = total ? `${current}/${total}` : "";
      ctx.onFindCount?.({ current, total });
    });
    return b;
  }

  async function openDoc(b, bytes) {
    const task = lib.getDocument({ data: bytes, cMapUrl: base + "cmaps/", cMapPacked: true, standardFontDataUrl: base + "standard_fonts/", isEvalSupported: false });
    b.doc = await task.promise;
    b.pdfViewer.setDocument(b.doc);
    b.linkService.setDocument(b.doc, null);
  }

  function disposeBundle(b) {
    try { b.pdfViewer.cleanup?.(); } catch { /* ignore */ }
    b.doc?.destroy();
    b.container.remove();
  }

  function adopt(b) {
    const old = cur;
    cur = b;
    b.container.style.visibility = "";
    placeholder.hidden = true;
    pageCount.textContent = b.doc.numPages;
    pageInput.value = b.pdfViewer.currentPageNumber || 1;
    if (old) disposeBundle(old);
  }

  if (data) {
    const b = makeBundle();
    await openDoc(b, data);
    adopt(b);
    ctx.setStatus?.(`${b.doc.numPages} page${b.doc.numPages === 1 ? "" : "s"}`);
  }

  async function reload(bytes) {
    const seq = ++reloadSeq;
    const b = makeBundle();
    b.container.style.visibility = "hidden";
    if (cur) {
      b.scaleValue = cur.pdfViewer.currentScaleValue;
      b.scroll = { top: cur.container.scrollTop, left: cur.container.scrollLeft };
    }
    const ready = new Promise((r) => { b.ready = r; });
    const drawn = new Promise((r) => b.eventBus.on("pagerendered", r));
    try {
      await openDoc(b, bytes);
      await ready;
      await Promise.race([drawn, new Promise((r) => setTimeout(r, 600))]);
    } catch (e) {
      disposeBundle(b);
      throw e;
    }
    if (destroyed || seq !== reloadSeq) { disposeBundle(b); return false; }
    adopt(b);
    return true;
  }

  const dispatchFind = (query, { again = false, prev = false } = {}) => {
    if (!cur) return;
    const q = String(query || "");
    if (!q) {
      findCount.textContent = "";
      ctx.onFindCount?.({ current: 0, total: 0 });
      cur.eventBus.dispatch("find", {
        source: null, type: "", query: "",
        caseSensitive: false, entireWord: false, highlightAll: false, findPrevious: false, matchDiacritics: false,
      });
      return;
    }
    cur.eventBus.dispatch("find", {
      source: null, type: again ? "again" : "", query: q,
      caseSensitive: false, entireWord: false, highlightAll: true, findPrevious: prev, matchDiacritics: false,
    });
  };

  const doFind = (again = false, prev = false) => dispatchFind(find.value, { again, prev });
  const V_ = () => cur?.pdfViewer;

  pageInput.addEventListener("change", () => { if (cur) V_().currentPageNumber = Math.min(cur.doc.numPages, Math.max(1, +pageInput.value || 1)); });
  zoomSel.addEventListener("change", () => { if (cur) V_().currentScaleValue = zoomSel.value; });
  wrap.querySelector("[data-a=prev]").onclick = () => V_()?.previousPage();
  wrap.querySelector("[data-a=next]").onclick = () => V_()?.nextPage();
  wrap.querySelector("[data-a=in]").onclick = () => V_()?.increaseScale();
  wrap.querySelector("[data-a=out]").onclick = () => V_()?.decreaseScale();
  wrap.querySelector("[data-a=find-prev]").onclick = () => { if (find.value) doFind(true, true); };
  wrap.querySelector("[data-a=find-next]").onclick = () => { if (find.value) doFind(true, false); };
  wrap.querySelector("[data-a=find-clear]").onclick = () => {
    find.value = "";
    dispatchFind("");
    find.focus();
  };

  const debouncedFind = debounce(() => doFind(), 180);
  find.addEventListener("input", () => {
    if (!find.value) dispatchFind("");
    else debouncedFind();
  });
  find.addEventListener("keydown", (e) => {
    if (e.key === "Enter") { e.preventDefault(); doFind(true, e.shiftKey); }
    else if (e.key === "Escape") { find.value = ""; dispatchFind(""); }
  });

  const onPdfKey = (e) => {
    if (document.querySelector(".modal-backdrop") || !cur) return;
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    if (e.key === "+" || e.key === "=") {
      e.preventDefault();
      cur.pdfViewer.increaseScale();
    } else if (e.key === "-" || e.key === "_") {
      e.preventDefault();
      cur.pdfViewer.decreaseScale();
    } else if (e.key === "0") {
      e.preventDefault();
      cur.pdfViewer.currentScaleValue = "page-width";
    }
  };
  document.addEventListener("keydown", onPdfKey);

  return {
    canEdit: false,
    el: wrap,
    setPath() {},
    reload,
    /** Show a message in place of the document (only while there is none). */
    setPlaceholder(text) {
      placeholder.querySelector("p").textContent = text || "";
      placeholder.hidden = !!cur || !text;
    },
    /** Slot in the toolbar for extra controls. */
    extraSlot: wrap.querySelector(".pdf-extra"),
    getViewer: () => cur?.pdfViewer || null,
    getContainer: () => cur?.container || null,
    find(query, opts) {
      if (query === undefined) { find.focus(); find.select(); return; }
      const { forward, again } = normalizeFindOpts(opts);
      find.value = query;
      dispatchFind(query, { again, prev: !forward });
    },
    clearFind() {
      find.value = "";
      dispatchFind("");
    },
    destroy() {
      destroyed = true;
      document.removeEventListener("keydown", onPdfKey);
      if (cur) disposeBundle(cur);
      cur = null;
    },
  };
}

// ------------------------------------------------------------------ DOCX (rendered in Rust: docx.rs)
//
// render_docx returns escaped HTML (no scripts, whitelisted inline styles), so it goes straight
// into the viewer. Images are served by the notefile protocol under doc.token until drop_preview.

async function docxView(ctx) {
  let currentPath = ctx.path;
  const wrap = h(`<div class="doc-wrap">
    <div class="sub-toolbar"><span class="note-badge">Preview</span><span class="muted">Word documents are read-only here — use “Open externally” to edit.</span></div>
    <div class="docx-scroll"><div class="docx-host"><div class="empty-state"><div class="spinner"></div><p>Loading document…</p></div></div></div>
  </div>`);
  ctx.el.appendChild(wrap);
  const host = wrap.querySelector(".docx-host");
  const doc = await invoke("render_docx", { root: ctx.root, path: currentPath });
  host.innerHTML = doc.html;
  ctx.onStats?.(doc.stats);
  ctx.onOutlineChange?.(doc.outline);

  // Links must never navigate the app window: external ones open in the browser.
  host.addEventListener("click", (e) => {
    const a = e.target.closest("a[href]");
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute("href") || "";
    if (href.startsWith("#")) {
      host.querySelector(`[id="${CSS.escape(href.slice(1))}"]`)?.scrollIntoView({ behavior: "smooth", block: "start" });
    } else if (/^(https?:|mailto:)/i.test(href)) {
      invoke("plugin:opener|open_url", { url: href }).catch((err) => toast(String(err), "error"));
    }
  });

  const finder = createDomFinder(() => host, ctx.onFindCount);
  return {
    canEdit: false,
    setPath(newPath) { currentPath = newPath; },
    find: (q, opts) => finder.find(q, opts),
    clearFind: () => finder.clear(),
    getWordStats: () => doc.stats,
    getOutline: () => doc.outline,
    jumpToHeading(idxOrSlug) {
      const hit = typeof idxOrSlug === "number" ? doc.outline[idxOrSlug] : doc.outline.find((x) => x.slug === idxOrSlug);
      if (hit) host.querySelector(`[id="${CSS.escape(hit.slug)}"]`)?.scrollIntoView({ behavior: "smooth", block: "start" });
    },
    destroy() { invoke("drop_preview", { token: doc.token }).catch(() => {}); },
  };
}

// ------------------------------------------------------------------ Spreadsheets (Rust: sheet_info / read_sheet_window / search_sheet / write_sheet)
//
// Virtualized grid: only the visible rows and columns (plus an overscan margin) are in the DOM,
// with spacer rows/columns standing in for the rest. Cells are fetched from Rust in tiles; Rust
// keeps the parsed workbook cached while the file is unchanged, so scrolling never re-parses it.

const ROW_H = 26, COL_W = 112, HEAD_W = 56;
const TILE_R = 100, TILE_C = 50, MAX_TILES = 300;
const OVERSCAN_R = 20, OVERSCAN_C = 4;

function colLabel(c) {
  let s = "";
  let n = c;
  while (n >= 0) {
    s = String.fromCharCode(65 + (n % 26)) + s;
    n = Math.floor(n / 26) - 1;
  }
  return s;
}

async function sheetView(ctx) {
  let currentPath = ctx.path;
  const info = await invoke("sheet_info", { root: ctx.root, path: currentPath });
  const writable = !!info?.writable;
  const format = String(info?.format || extOf(currentPath) || "").toUpperCase();
  const truncated = !!info?.truncated;
  const canEditCell = ctx.edit && writable;
  const sheets = info?.sheets?.length
    ? info.sheets.map((s) => ({ name: s.name, rows: s.total_rows || 0, cols: s.total_cols || 0 }))
    : [{ name: "Sheet1", rows: 0, cols: 0 }];
  const edits = new Map(); // sheetIndex -> Map("r,c" -> rawValueString)
  // `${sheet}:${tileRow}:${tileCol}` -> Map("r,c" -> cell), or "loading". Insertion order = LRU.
  const tiles = new Map();
  let destroyed = false;

  const badge = canEditCell
    ? `<span class="note-badge edit">Editing</span><span class="muted">Click a cell to change it. Ctrl+S saves.</span>`
    : !writable
      ? `<span class="note-badge">Read-only</span><span class="muted">${esc(format || "Legacy")} spreadsheets are view-only — use “Open externally” to edit.</span>`
      : `<span class="muted">${sheets.length} sheet${sheets.length > 1 ? "s" : ""}</span>`;
  const truncNote = truncated ? `<span class="muted">· Very large workbook: only the first part is shown.</span>` : "";

  const wrap = h(`<div class="sheet-wrap">
    <div class="sub-toolbar">${badge}${truncNote}</div>
    <div class="sheet-scroll"><table class="grid virtual"><colgroup></colgroup><thead></thead><tbody></tbody></table></div>
    <div class="sheet-tabs"></div>
  </div>`);
  ctx.el.appendChild(wrap);
  const scroll = wrap.querySelector(".sheet-scroll");
  const table = wrap.querySelector("table");
  const colgroup = table.querySelector("colgroup");
  const thead = table.querySelector("thead");
  const tbody = table.querySelector("tbody");
  const tabs = wrap.querySelector(".sheet-tabs");
  let active = 0;
  let extraRows = 0; // grows when Enter walks past the last row in edit mode
  let rowH = ROW_H;
  let win = null; // rendered window { si, r0, r1, c0, c1 }
  let tdIndex = new Map(); // "r,c" -> td of the rendered window

  // Find state (hits come from Rust, merged with unsaved edits)
  let findQuery = "";
  let hits = [];
  let hitIdx = -1;
  let hitSet = new Set();
  let activeHit = null;
  let findSeq = 0;

  const dims = () => {
    const s = sheets[active];
    return {
      rows: Math.max(s.rows, 1) + (canEditCell ? 20 + extraRows : 0),
      cols: Math.max(s.cols, canEditCell ? 9 : 1),
    };
  };

  // ---- tiles
  const tileKey = (si, tr, tc) => `${si}:${tr}:${tc}`;
  const getCell = (si, r, c) => {
    const t = tiles.get(tileKey(si, Math.floor(r / TILE_R), Math.floor(c / TILE_C)));
    return t instanceof Map ? t.get(`${r},${c}`) : undefined;
  };
  const loadTile = (si, tr, tc) => {
    const k = tileKey(si, tr, tc);
    const have = tiles.get(k);
    if (have !== undefined) {
      tiles.delete(k);
      tiles.set(k, have);
      return;
    }
    tiles.set(k, "loading");
    invoke("read_sheet_window", {
      root: ctx.root, path: currentPath, sheetIndex: si,
      rowStart: tr * TILE_R, rowCount: TILE_R, colStart: tc * TILE_C, colCount: TILE_C,
    }).then((cells) => {
      if (destroyed || tiles.get(k) !== "loading") return;
      const m = new Map();
      for (const cell of cells) m.set(`${cell.r},${cell.c}`, cell);
      tiles.set(k, m);
      while (tiles.size > MAX_TILES) tiles.delete(tiles.keys().next().value);
      if (si === active) fillTile(tr, tc);
    }).catch((err) => {
      if (tiles.get(k) === "loading") tiles.delete(k);
      if (!destroyed) ctx.setStatus?.(`Could not read cells: ${err}`);
    });
  };

  const cellDisplay = (si, r, c) => {
    const edited = edits.get(si)?.get(`${r},${c}`);
    if (edited !== undefined) {
      const isFormula = edited.startsWith("=");
      const isNum = !isFormula && edited.trim() !== "" && !isNaN(Number(edited));
      return { txt: edited, rawEdit: edited, cls: (isNum ? "num " : "") + (isFormula ? "formula" : ""), title: isFormula ? edited : "" };
    }
    const cell = getCell(si, r, c);
    if (!cell) return { txt: "", rawEdit: "", cls: "", title: "" };
    let txt = cell.value ?? "";
    const formulaOnly = cell.formula && txt === "";
    if (formulaOnly) txt = "=" + cell.formula;
    const isNum = cell.kind === "number";
    const isErr = cell.kind === "error";
    const cls = (isNum ? "num " : "") + (isErr ? "err " : "") + (cell.formula ? "formula" : "");
    const title = cell.formula ? (cell.formula.startsWith("=") ? cell.formula : "=" + cell.formula) : "";
    const rawEdit = cell.formula ? title : txt;
    return { txt, rawEdit, cls, title };
  };

  const hitCls = (k) => (hitSet.has(k) ? (k === activeHit ? " nd-cell-hit nd-cell-active" : " nd-cell-hit") : "");

  const setTd = (td, r, c) => {
    const d = cellDisplay(active, r, c);
    td.textContent = d.txt;
    td.className = d.cls + hitCls(`${r},${c}`);
    if (d.title) td.title = d.title; else td.removeAttribute("title");
  };

  // Fill freshly loaded cells into the rendered window, leaving a cell being edited alone.
  const fillTile = (tr, tc) => {
    if (!win || win.si !== active) return;
    const ra = Math.max(win.r0, tr * TILE_R), rb = Math.min(win.r1, (tr + 1) * TILE_R);
    const ca = Math.max(win.c0, tc * TILE_C), cb = Math.min(win.c1, (tc + 1) * TILE_C);
    const focused = document.activeElement;
    for (let r = ra; r < rb; r++) {
      for (let c = ca; c < cb; c++) {
        const td = tdIndex.get(`${r},${c}`);
        if (td && td !== focused) setTd(td, r, c);
      }
    }
  };

  // ---- geometry
  const visibleRange = () => {
    const { rows, cols } = dims();
    const headH = thead.offsetHeight || rowH;
    const top = scroll.scrollTop, left = scroll.scrollLeft;
    const viewH = Math.max(rowH, (scroll.clientHeight || 600) - headH);
    const viewW = Math.max(COL_W, (scroll.clientWidth || 1000) - HEAD_W);
    return {
      r0: Math.min(rows, Math.floor(top / rowH)),
      r1: Math.min(rows, Math.ceil((top + viewH) / rowH)),
      c0: Math.min(cols, Math.floor(left / COL_W)),
      c1: Math.min(cols, Math.ceil((left + viewW) / COL_W)),
    };
  };

  const ensureVisible = (r, c, center = false) => {
    const headH = thead.offsetHeight || rowH;
    const viewH = scroll.clientHeight - headH, viewW = scroll.clientWidth - HEAD_W;
    const y = r * rowH, x = c * COL_W;
    if (center) {
      scroll.scrollTop = Math.max(0, y - (viewH - rowH) / 2);
      scroll.scrollLeft = Math.max(0, x - (viewW - COL_W) / 2);
      return;
    }
    if (y < scroll.scrollTop) scroll.scrollTop = y;
    else if (y + rowH > scroll.scrollTop + viewH) scroll.scrollTop = y + rowH - viewH;
    if (x < scroll.scrollLeft) scroll.scrollLeft = x;
    else if (x + COL_W > scroll.scrollLeft + viewW) scroll.scrollLeft = x + COL_W - viewW;
  };

  // ---- render
  const render = (force = false) => {
    if (destroyed) return;
    const { rows, cols } = dims();
    const vis = visibleRange();
    if (!force && win && win.si === active && vis.r0 >= win.r0 && vis.r1 <= win.r1 && vis.c0 >= win.c0 && vis.c1 <= win.c1) return;

    // A cell being edited is rebuilt below; keep what was typed and the focus.
    const focused = document.activeElement?.closest?.("td[data-r]");
    const draft = focused && tbody.contains(focused)
      ? { r: +focused.dataset.r, c: +focused.dataset.c, text: focused.textContent }
      : null;

    const r0 = Math.max(0, vis.r0 - OVERSCAN_R), r1 = Math.min(rows, vis.r1 + OVERSCAN_R);
    const c0 = Math.max(0, vis.c0 - OVERSCAN_C), c1 = Math.min(cols, vis.c1 + OVERSCAN_C);
    win = { si: active, r0, r1, c0, c1 };

    const padL = c0 * COL_W, padR = (cols - c1) * COL_W;
    table.style.width = `${HEAD_W + cols * COL_W}px`;
    colgroup.innerHTML = `<col style="width:${HEAD_W}px">`
      + (padL ? `<col style="width:${padL}px">` : "")
      + `<col style="width:${COL_W}px">`.repeat(c1 - c0)
      + (padR ? `<col style="width:${padR}px">` : "");

    let head = `<tr><th class="corner"></th>${padL ? `<th class="pad"></th>` : ""}`;
    for (let c = c0; c < c1; c++) head += `<th>${colLabel(c)}</th>`;
    head += `${padR ? `<th class="pad"></th>` : ""}</tr>`;
    thead.innerHTML = head;

    const span = 1 + (padL ? 1 : 0) + (c1 - c0) + (padR ? 1 : 0);
    const ce = canEditCell ? ' contenteditable="plaintext-only"' : "";
    let body = r0 ? `<tr class="pad" style="height:${r0 * rowH}px"><td class="pad" colspan="${span}"></td></tr>` : "";
    for (let r = r0; r < r1; r++) {
      body += `<tr><th>${r + 1}</th>${padL ? `<td class="pad"></td>` : ""}`;
      for (let c = c0; c < c1; c++) {
        const { txt, cls, title } = cellDisplay(active, r, c);
        body += `<td class="${cls}${hitCls(`${r},${c}`)}" data-r="${r}" data-c="${c}"${title ? ` title="${esc(title)}"` : ""}${ce}>${esc(txt)}</td>`;
      }
      body += `${padR ? `<td class="pad"></td>` : ""}</tr>`;
    }
    if (rows > r1) body += `<tr class="pad" style="height:${(rows - r1) * rowH}px"><td class="pad" colspan="${span}"></td></tr>`;
    tbody.innerHTML = body;

    tdIndex = new Map();
    for (const td of tbody.querySelectorAll("td[data-r]")) tdIndex.set(`${td.dataset.r},${td.dataset.c}`, td);

    for (let tr = Math.floor(r0 / TILE_R); tr <= Math.floor(Math.max(r0, r1 - 1) / TILE_R); tr++) {
      for (let tc = Math.floor(c0 / TILE_C); tc <= Math.floor(Math.max(c0, c1 - 1) / TILE_C); tc++) loadTile(active, tr, tc);
    }

    if (draft) {
      const td = tdIndex.get(`${draft.r},${draft.c}`);
      if (td) {
        td.focus({ preventScroll: true });
        td.textContent = draft.text;
        const sel = window.getSelection();
        sel?.selectAllChildren(td);
        sel?.collapseToEnd();
      } else {
        commitCell(draft.r, draft.c, draft.text);
      }
    }
  };

  // Rows are a fixed height; adopt the real one once if the engine lays them out differently.
  const calibrate = () => {
    const tr = tbody.querySelector("tr:not(.pad)");
    const measured = tr?.getBoundingClientRect().height;
    if (measured && Math.abs(measured - rowH) > 0.5) {
      rowH = measured;
      render(true);
    }
  };

  const drawTabs = () => {
    tabs.innerHTML = sheets.map((s, i) => `<button class="${i === active ? "active" : ""}" data-i="${i}">${esc(s.name)}</button>`).join("");
    tabs.querySelectorAll("button").forEach((b) => (b.onclick = () => {
      if (+b.dataset.i === active) return;
      document.activeElement?.blur?.();
      active = +b.dataset.i;
      extraRows = 0;
      clearCellFind();
      scroll.scrollTop = 0;
      scroll.scrollLeft = 0;
      render(true);
      drawTabs();
    }));
  };

  let raf = 0;
  const onScroll = () => {
    if (!raf) raf = requestAnimationFrame(() => { raf = 0; render(); });
  };
  scroll.addEventListener("scroll", onScroll, { passive: true });
  const ro = new ResizeObserver(() => render());
  ro.observe(scroll);

  render(true);
  calibrate();
  drawTabs();

  // ---- editing
  function commitCell(r, c, val) {
    const { rawEdit } = cellDisplay(active, r, c);
    if (val === rawEdit) return false;
    if (!edits.has(active)) edits.set(active, new Map());
    edits.get(active).set(`${r},${c}`, val);
    ctx.onDirty(true);
    return true;
  }

  const focusCell = (r, c) => {
    const { rows, cols } = dims();
    if (r < 0 || c < 0 || c >= cols) return;
    if (r >= rows) return;
    if (canEditCell && r >= rows - 1) extraRows += 20;
    ensureVisible(r, c);
    render();
    tdIndex.get(`${r},${c}`)?.focus();
  };

  if (canEditCell) {
    scroll.addEventListener("focusin", (e) => {
      const td = e.target.closest("td[data-r]");
      if (!td) return;
      const r = +td.dataset.r, c = +td.dataset.c;
      const cell = getCell(active, r, c);
      const edited = edits.get(active)?.get(`${r},${c}`);
      if (edited === undefined && cell?.formula) {
        td.textContent = cell.formula.startsWith("=") ? cell.formula : "=" + cell.formula;
      }
    });
    scroll.addEventListener("focusout", (e) => {
      const td = e.target.closest("td[data-r]");
      if (!td) return;
      const r = +td.dataset.r, c = +td.dataset.c;
      if (!commitCell(r, c, td.textContent)) {
        // Unchanged: show the value again instead of the formula.
        const edited = edits.get(active)?.get(`${r},${c}`);
        const cell = getCell(active, r, c);
        if (edited === undefined && cell?.formula && cell.value !== "") td.textContent = cell.value;
        return;
      }
      setTd(td, r, c);
    });
    scroll.addEventListener("keydown", (e) => {
      const td = e.target.closest("td[data-r]");
      if (!td) return;
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        const r = +td.dataset.r, c = +td.dataset.c;
        const nr = e.key === "Enter" ? r + (e.shiftKey ? -1 : 1) : r;
        const nc = e.key === "Tab" ? c + (e.shiftKey ? -1 : 1) : c;
        focusCell(nr, nc);
      } else if (e.key === "Escape") td.blur();
    });
  }

  // ---- find (whole sheet, via Rust)
  const emitFind = () => {
    const res = { current: hits.length ? hitIdx + 1 : 0, total: hits.length };
    ctx.onFindCount?.(res);
    return res;
  };
  const repaintHits = () => {
    for (const [k, td] of tdIndex) {
      td.classList.toggle("nd-cell-hit", hitSet.has(k));
      td.classList.toggle("nd-cell-active", k === activeHit);
    }
  };
  function clearCellFind() {
    findSeq++;
    findQuery = "";
    hits = [];
    hitIdx = -1;
    hitSet = new Set();
    activeHit = null;
    repaintHits();
    return emitFind();
  }
  const setActiveHit = (idx) => {
    if (!hits.length) { hitIdx = -1; activeHit = null; repaintHits(); return; }
    hitIdx = ((idx % hits.length) + hits.length) % hits.length;
    const [r, c] = hits[hitIdx];
    activeHit = `${r},${c}`;
    ensureVisible(r, c, true);
    render();
    repaintHits();
  };
  const findCells = async (query, opts) => {
    const { forward, again } = normalizeFindOpts(opts);
    const q = String(query || "");
    if (!q) return clearCellFind();
    if (again && q === findQuery && hits.length) {
      setActiveHit(hitIdx + (forward ? 1 : -1));
      return emitFind();
    }
    const seq = ++findSeq;
    const si = active;
    let found = [];
    try {
      found = await invoke("search_sheet", { root: ctx.root, path: currentPath, sheetIndex: si, query: q });
    } catch (err) {
      ctx.setStatus?.(`Find failed: ${err}`);
    }
    if (destroyed || seq !== findSeq || si !== active) return emitFind();
    // Unsaved edits win over what is on disk.
    const ed = edits.get(si);
    if (ed?.size) {
      const ql = q.toLowerCase();
      found = found.filter(([r, c]) => !ed.has(`${r},${c}`));
      for (const [k, v] of ed) if (v.toLowerCase().includes(ql)) found.push(k.split(",").map(Number));
      found.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    }
    findQuery = q;
    hits = found;
    hitSet = new Set(found.map(([r, c]) => `${r},${c}`));
    if (hits.length) setActiveHit(forward ? 0 : hits.length - 1);
    else { activeHit = null; repaintHits(); }
    return emitFind();
  };

  return {
    canEdit: writable,
    setPath(newPath) { currentPath = newPath; },
    find: findCells,
    clearFind: clearCellFind,
    async save() {
      if (!writable) return false;
      document.activeElement?.blur?.();
      const changes = [];
      for (const [si, cellMap] of edits.entries()) {
        const sheetName = sheets[si].name;
        for (const [rc, val] of cellMap.entries()) {
          const [r, c] = rc.split(",").map(Number);
          changes.push({ sheet: sheetName, r, c, value: val });
        }
      }
      if (!changes.length) {
        ctx.onDirty(false);
        return true;
      }
      await invoke("write_sheet", { root: ctx.root, path: currentPath, edits: changes });
      // Patch tiles already loaded; tiles fetched later come from the re-read file.
      for (const [si, cellMap] of edits.entries()) {
        const s = sheets[si];
        for (const [rc, val] of cellMap.entries()) {
          const [r, c] = rc.split(",").map(Number);
          if (val !== "") {
            if (r + 1 > s.rows) s.rows = r + 1;
            if (c + 1 > s.cols) s.cols = c + 1;
          }
          const tile = tiles.get(tileKey(si, Math.floor(r / TILE_R), Math.floor(c / TILE_C)));
          if (!(tile instanceof Map)) continue;
          if (val === "") {
            tile.delete(rc);
          } else if (val.startsWith("=")) {
            tile.set(rc, { r, c, value: "", formula: val.slice(1), kind: "string" });
          } else {
            const isNum = val.trim() !== "" && !isNaN(Number(val));
            const low = val.trim().toLowerCase();
            const kind = isNum ? "number" : (low === "true" || low === "false" ? "bool" : "string");
            tile.set(rc, { r, c, value: val, formula: null, kind });
          }
        }
      }
      edits.clear();
      ctx.onDirty(false);
      render(true);
      return true;
    },
    destroy() {
      destroyed = true;
      cancelAnimationFrame(raf);
      ro.disconnect();
      scroll.removeEventListener("scroll", onScroll);
    },
  };
}

// ------------------------------------------------------------------ PPTX (Rust: render_pptx)
//
// Each slide arrives as a self-contained HTML fragment (positioned in percentages, sized in cqw so it
// scales with the card). Pictures load from the `__docx/<token>/` route until `drop_preview(token)`.

async function pptxView(ctx) {
  let currentPath = ctx.path;
  const noLo = ctx.hasLibreOffice === false;
  const wrap = h(`<div class="slides-wrap">
    <div class="sub-toolbar"><span class="note-badge">Preview</span><span class="muted slide-info">Loading slides…</span><span class="grow"></span>
      <button class="btn small" data-a="hifi" ${noLo ? "disabled" : ""} title="${noLo ? "Install LibreOffice to enable high-fidelity previews" : "Render with LibreOffice for best fidelity"}">High-fidelity preview</button></div>
    <div class="slides-scroll"></div>
  </div>`);
  ctx.el.appendChild(wrap);
  const list = wrap.querySelector(".slides-scroll");
  if (!noLo) wrap.querySelector("[data-a=hifi]").onclick = () => hifi();
  let token = null;
  const finder = createDomFinder(() => list, ctx.onFindCount);

  async function hifi() {
    try {
      wrap.querySelector(".slide-info").textContent = "Converting with LibreOffice…";
      const buf = await invoke("convert_to_pdf", { root: ctx.root, path: currentPath });
      cleanup();
      ctx.el.replaceChildren();
      // The PDF viewer replaces these hooks; drop ours first so none linger if it has no find.
      ctrl.find = ctrl.clearFind = undefined;
      Object.assign(ctrl, await pdfView({ ...ctx, path: currentPath }, new Uint8Array(buf), "LibreOffice preview"));
    } catch (e) {
      toast(String(e), "error");
      wrap.querySelector(".slide-info").textContent = "";
    }
  }
  function cleanup() {
    if (token) invoke("drop_preview", { token }).catch(() => {});
    token = null;
  }

  const ctrl = {
    canEdit: false,
    setPath(newPath) { currentPath = newPath; },
    find: (q, opts) => finder.find(q, opts),
    clearFind: () => finder.clear(),
    destroy: () => cleanup(),
  };

  // Links must never navigate the app window: external ones open in the browser.
  list.addEventListener("click", (e) => {
    const a = e.target.closest("a[href]");
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute("href") || "";
    if (/^(https?:|mailto:)/i.test(href)) {
      invoke("plugin:opener|open_url", { url: href }).catch((err) => toast(String(err), "error"));
    }
  });

  try {
    const deck = await invoke("render_pptx", { root: ctx.root, path: currentPath });
    token = deck.token;
    const n = deck.slide_count;
    wrap.querySelector(".slide-info").textContent = `${n} slide${n === 1 ? "" : "s"}`;
    ctx.setStatus(`${n} slides`);
    const frag = document.createDocumentFragment();
    deck.slides.forEach((html, i) => {
      const card = h(`<div class="slide-card" data-i="${i}"></div>`);
      card.innerHTML = html;
      card.appendChild(h(`<span class="slide-no" data-n="${i + 1}"></span>`));
      frag.appendChild(card);
    });
    list.appendChild(frag);
  } catch (e) {
    list.innerHTML = `<div class="empty-state"><p>This presentation could not be previewed: ${esc(e.message || e)}</p></div>`;
  }
  return ctrl;
}

// ------------------------------------------------------------------ Legacy office (.doc .odt .ppt .odp .rtf) via LibreOffice

async function officeView(ctx) {
  let currentPath = ctx.path;
  const box = h(`<div class="empty-state"><div class="spinner"></div><p>Preparing preview with LibreOffice…</p></div>`);
  ctx.el.appendChild(box);
  try {
    const buf = await invoke("convert_to_pdf", { root: ctx.root, path: currentPath });
    box.remove();
    return await pdfView({ ...ctx, path: currentPath }, new Uint8Array(buf), "LibreOffice preview");
  } catch (e) {
    box.remove();
    return otherView({ ...ctx, path: currentPath }, String(e));
  }
}

// ------------------------------------------------------------------ Anything else

function otherView(ctx, message = "") {
  let currentPath = ctx.path;
  const el = h(`<div class="empty-state">
    <div class="big-icon">${icon("file")}</div>
    <h2>${esc(currentPath.split("/").pop())}</h2>
    <p class="muted">${esc(message || "NoteDeck can't preview this file type.")}</p>
    <button class="btn primary">${icon("external")} Open with default app</button>
  </div>`);
  el.querySelector("button").onclick = () => invoke("open_external", { root: ctx.root, path: currentPath }).catch((e) => toast(String(e), "error"));
  ctx.el.appendChild(el);
  return {
    canEdit: false,
    setPath(newPath) {
      currentPath = newPath;
      const h2 = el.querySelector("h2");
      if (h2) h2.textContent = currentPath.split("/").pop();
    },
  };
}
