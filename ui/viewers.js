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

import { invoke, fileUrl, dirUrl, esc, h, debounce, extOf, baseName, icon, toast } from "./util.js";

const SANDBOX = "allow-scripts allow-popups allow-forms allow-modals allow-downloads";

export const EDITABLE = new Set(["markdown", "html", "text", "sheet"]);

const SYNC_ICON = `<svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m7 15 5 5 5-5"/><path d="m7 9 5-5 5 5"/></svg>`;

let frameSeq = 0;

export async function openViewer(ctx) {
  switch (ctx.kind) {
    case "html": return ctx.edit ? htmlEditor(ctx) : htmlView(ctx);
    case "markdown": return ctx.edit ? markdownEditor(ctx) : markdownView(ctx);
    case "text": return textView(ctx);
    case "image": return imageView(ctx);
    case "pdf": return pdfView(ctx, await readBytes(ctx));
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

function computeWordStats(text, isMarkdown = false) {
  let body = text || "";
  if (isMarkdown) {
    body = body.replace(/^---\r?\n[\s\S]*?\r?\n---\r?\n/, "");
  }
  const trimmed = body.trim();
  const words = trimmed ? trimmed.split(/\s+/).length : 0;
  const chars = body.length;
  const readingMins = words ? Math.max(1, Math.ceil(words / 200)) : 0;
  return { words, chars, readingMins };
}

function slugify(text) {
  return text
    .toLowerCase()
    .trim()
    .replace(/[`*_~]/g, "")
    .replace(/[^\p{L}\p{N}\s-]/gu, "")
    .replace(/\s+/g, "-")
    .replace(/-+/g, "-")
    .replace(/^-|-$/g, "");
}

function extractMarkdownOutline(text) {
  const headings = [];
  const seen = new Map();
  const lines = (text || "").split(/\r?\n/);
  let inFence = false;
  let fenceChar = "";
  let i = 0;
  // Skip YAML front matter
  if (lines[0] === "---") {
    for (let j = 1; j < lines.length; j++) {
      if (lines[j] === "---") { i = j + 1; break; }
    }
  }
  for (; i < lines.length; i++) {
    const line = lines[i];
    const fm = line.match(/^\s*(`{3,}|~{3,})/);
    if (fm) {
      const ch = fm[1][0];
      if (!inFence) { inFence = true; fenceChar = ch; }
      else if (ch === fenceChar) { inFence = false; fenceChar = ""; }
      continue;
    }
    if (inFence) continue;
    const m = line.match(/^\s{0,3}(#{1,4})\s+(.+?)(?:\s+#+)?\s*$/);
    if (!m) continue;
    const level = m[1].length;
    const raw = m[2].replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/[`*_~]/g, "").trim();
    const base = slugify(raw) || "section";
    const count = seen.get(base) || 0;
    seen.set(base, count + 1);
    const slug = count ? `${base}-${count}` : base;
    headings.push({ level, text: raw, slug, id: slug, line: i, index: headings.length });
  }
  return headings;
}

const IFRAME_BRIDGE_STYLE = `
mark.nd-find-hit { background: rgba(250, 204, 21, 0.38); color: inherit; border-radius: 2px; padding: 0 1px; }
mark.nd-find-hit.nd-find-active { background: #f59e0b; color: #111; }
`;

function buildIframeBridgeScript(token) {
  const safeToken = JSON.stringify(token);
  return `(function(){
  var TOKEN = ${safeToken};
  var suppressScroll = false;
  var suppressTimer = null;
  var scrollRaf = null;
  var lastQuery = "";
  var hits = [];
  var activeIdx = -1;

  function maxScroll() {
    return Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
  }
  function clearMarks() {
    if (!hits.length) {
      var stray = document.querySelectorAll("mark.nd-find-hit");
      for (var s = 0; s < stray.length; s++) {
        var st = stray[s];
        st.replaceWith(document.createTextNode(st.textContent));
      }
      hits = [];
      activeIdx = -1;
      document.body && document.body.normalize();
      return;
    }
    for (var i = 0; i < hits.length; i++) {
      var m = hits[i];
      if (m.parentNode) m.replaceWith(document.createTextNode(m.textContent));
    }
    hits = [];
    activeIdx = -1;
    document.body && document.body.normalize();
  }
  function postCount() {
    try {
      window.parent.postMessage({ nd: true, type: "find-count", token: TOKEN, current: hits.length ? activeIdx + 1 : 0, total: hits.length }, "*");
    } catch (e) {}
  }
  function setActive(idx, doScroll) {
    if (!hits.length) { activeIdx = -1; return; }
    if (activeIdx >= 0 && hits[activeIdx]) hits[activeIdx].classList.remove("nd-find-active");
    activeIdx = ((idx % hits.length) + hits.length) % hits.length;
    var el = hits[activeIdx];
    el.classList.add("nd-find-active");
    if (doScroll) {
      try { el.scrollIntoView({ behavior: "smooth", block: "center" }); } catch (e) {}
    }
  }
  function runFind(query, forward, again, preserveActive) {
    var q = String(query || "");
    if (!q) {
      lastQuery = "";
      clearMarks();
      postCount();
      return;
    }
    if (again && q === lastQuery && hits.length) {
      setActive(activeIdx + (forward ? 1 : -1), true);
      postCount();
      return;
    }
    var prevIdx = activeIdx;
    clearMarks();
    lastQuery = q;
    var ql = q.toLowerCase();
    var body = document.body;
    if (!body) { postCount(); return; }
    var walker = document.createTreeWalker(body, NodeFilter.SHOW_TEXT, {
      acceptNode: function(node) {
        var p = node.parentElement;
        if (!p) return NodeFilter.FILTER_REJECT;
        var tag = p.tagName;
        if (tag === "SCRIPT" || tag === "STYLE" || tag === "NOSCRIPT" || tag === "TEXTAREA" || tag === "INPUT") return NodeFilter.FILTER_REJECT;
        return node.nodeValue && node.nodeValue.toLowerCase().indexOf(ql) !== -1 ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
      }
    });
    var nodes = [];
    var n;
    while ((n = walker.nextNode())) nodes.push(n);
    var qlLen = q.length;
    for (var i = 0; i < nodes.length; i++) {
      var tn = nodes[i];
      var txt = tn.nodeValue;
      var low = txt.toLowerCase();
      var pos = low.indexOf(ql);
      if (pos === -1) continue;
      var frag = document.createDocumentFragment();
      var last = 0;
      while (pos !== -1) {
        if (pos > last) frag.appendChild(document.createTextNode(txt.slice(last, pos)));
        var mk = document.createElement("mark");
        mk.className = "nd-find-hit";
        mk.textContent = txt.slice(pos, pos + qlLen);
        frag.appendChild(mk);
        hits.push(mk);
        last = pos + qlLen;
        pos = low.indexOf(ql, last);
      }
      if (last < txt.length) frag.appendChild(document.createTextNode(txt.slice(last)));
      tn.parentNode.replaceChild(frag, tn);
    }
    if (hits.length) {
      var nextIdx = preserveActive && prevIdx >= 0 ? Math.min(prevIdx, hits.length - 1) : (forward ? 0 : hits.length - 1);
      setActive(nextIdx, !preserveActive);
    }
    postCount();
  }
  function setSuppress() {
    suppressScroll = true;
    clearTimeout(suppressTimer);
    suppressTimer = setTimeout(function(){ suppressScroll = false; }, 100);
  }
  window.addEventListener("scroll", function() {
    if (suppressScroll || scrollRaf) return;
    scrollRaf = requestAnimationFrame(function() {
      scrollRaf = null;
      var ms = maxScroll();
      var ratio = ms > 0 ? window.scrollY / ms : 0;
      try { window.parent.postMessage({ nd: true, type: "scroll", token: TOKEN, ratio: ratio }, "*"); } catch (e) {}
    });
  }, { passive: true });

  window.addEventListener("message", function(e) {
    if (e.source !== window.parent) return;
    var d = e.data;
    if (!d || d.nd !== true || d.token !== TOKEN) return;
    if (d.type === "html") {
      var prevY = window.scrollY;
      hits = [];
      document.body.innerHTML = d.html;
      if (d.scrollRatio != null) {
        setSuppress();
        window.scrollTo(0, d.scrollRatio * maxScroll());
      } else {
        setSuppress();
        window.scrollTo(0, prevY);
      }
      if (lastQuery) runFind(lastQuery, true, false, true);
    } else if (d.type === "theme") {
      document.documentElement.dataset.theme = d.theme;
    } else if (d.type === "css") {
      var st = document.getElementById("nd-md-css");
      if (st) st.textContent = d.css;
    } else if (d.type === "base") {
      var b = document.querySelector("base");
      if (b) b.setAttribute("href", d.href);
      else if (document.head) {
        b = document.createElement("base");
        b.setAttribute("href", d.href);
        document.head.insertBefore(b, document.head.firstChild);
      }
    } else if (d.type === "scroll-ratio") {
      setSuppress();
      window.scrollTo(0, d.ratio * maxScroll());
    } else if (d.type === "scroll-heading") {
      var hs = document.querySelectorAll("h1, h2, h3, h4");
      var target = null;
      if (typeof d.target === "number") target = hs[d.target];
      else if (d.target) target = document.getElementById(String(d.target)) || hs[d.index];
      if (!target && d.index != null) target = hs[d.index];
      if (target) {
        setSuppress();
        target.scrollIntoView({ behavior: "smooth", block: "start" });
      }
    } else if (d.type === "find") {
      runFind(d.query, d.forward !== false, !!d.again, false);
    } else if (d.type === "clear-find") {
      lastQuery = "";
      clearMarks();
      postCount();
    }
  });
})();`;
}

function buildMdDoc(body, css, theme, base, token) {
  return `<!DOCTYPE html><html data-theme="${esc(theme)}"><head><meta charset="utf-8"><base href="${esc(base)}"><style id="nd-md-css">${css}</style><style>${IFRAME_BRIDGE_STYLE}</style></head><body>${body}</body><script>${buildIframeBridgeScript(token)}</script></html>`;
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

function createTextareaFinder(ta, onCount) {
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

function injectIntoHtml(html, base, token) {
  const headInject = `<base href="${esc(base)}"><style>${IFRAME_BRIDGE_STYLE}</style>`;
  let out = html;
  if (/<head[^>]*>/i.test(out)) out = out.replace(/<head[^>]*>/i, (m) => m + headInject);
  else out = headInject + out;
  const bridge = `<script>${buildIframeBridgeScript(token)}</script>`;
  if (/<\/body>/i.test(out)) out = out.replace(/<\/body>/i, bridge + "</body>");
  else out += bridge;
  return out;
}

async function htmlView(ctx) {
  let currentPath = ctx.path;
  const token = `nd-${++frameSeq}`;
  const raw = await invoke("read_text", { root: ctx.root, path: currentPath });
  const base = dirUrl(ctx.root, currentPath);
  const pf = frame(null, { srcdoc: injectIntoHtml(raw, base, token) });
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
    destroy() { window.removeEventListener("message", onMsg); },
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

async function renderMdBody(text) {
  return await invoke("render_markdown", { text });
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
  const body = await renderMdBody(text);
  const outline = extractMarkdownOutline(text);
  const stats = computeWordStats(text, true);
  ctx.onStats?.(stats);
  ctx.onOutlineChange?.(outline);

  const pf = frame(null, { srcdoc: buildMdDoc(body, mdCss, currentTheme, dirUrl(ctx.root, currentPath), token) });
  pf.addEventListener("load", () => {
    try { pf.contentWindow?.postMessage({ nd: true, token, type: "theme", theme: currentTheme }, "*"); } catch { /* ignore */ }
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
      post({ type: "theme", theme: newTheme });
    },
    getWordStats: () => stats,
    getOutline: () => outline,
    jumpToHeading(idxOrSlug) {
      let index = null;
      if (typeof idxOrSlug === "number") index = idxOrSlug;
      else {
        const hit = outline.find((h) => h.slug === idxOrSlug || h.id === idxOrSlug);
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
  let outline = isMd ? extractMarkdownOutline(text) : [];
  let stats = isMd ? computeWordStats(text, true) : null;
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
      const body = await renderMdBody(src);
      if (destroyed || seq !== renderSeq) return;
      if (!pf || forceInit) {
        frameReady = false;
        pf = frame(null, { srcdoc: buildMdDoc(body, mdCss, currentTheme, base, token) });
        pf.addEventListener("load", () => {
          frameReady = true;
          post({ type: "theme", theme: currentTheme });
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
    const nf = frame(null, { srcdoc: injectIntoHtml(src, base, token) });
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
  const emitMeta = debounce(() => {
    if (destroyed || !isMd) return;
    stats = computeWordStats(ta.value, true);
    outline = extractMarkdownOutline(ta.value);
    ctx.onStats?.(stats);
    ctx.onOutlineChange?.(outline);
  }, 180);

  if (isMd) {
    ctx.onStats?.(stats);
    ctx.onOutlineChange?.(outline);
  }

  ta.addEventListener("scroll", () => {
    if (!scrollSync || suppressTaScroll) return;
    post({ type: "scroll-ratio", ratio: ratioOfTa() });
  }, { passive: true });

  ta.addEventListener("input", () => {
    ctx.onDirty(ta.value !== original);
    refresh();
    emitMeta();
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
      if (isMd) post({ type: "theme", theme: newTheme });
    },
    getWordStats: () => (isMd ? computeWordStats(ta.value, true) : null),
    getOutline: () => (isMd ? extractMarkdownOutline(ta.value) : []),
    jumpToHeading(idxOrSlug) {
      if (!isMd) return;
      const curOutline = extractMarkdownOutline(ta.value);
      const hit = typeof idxOrSlug === "number"
        ? curOutline[idxOrSlug]
        : curOutline.find((h) => h.slug === idxOrSlug || h.id === idxOrSlug);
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
    },
  };
}

function dragGutter(wrap) {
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
  const initialStats = computeWordStats(text, false);
  ctx.onStats?.(initialStats);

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
      getWordStats: () => initialStats,
      find: (q, opts) => finder.find(q, opts),
      clearFind: () => finder.clear(),
    };
  }

  const ta = h(`<textarea class="editor full" spellcheck="false"></textarea>`);
  ta.value = text;
  let original = text;
  const emitStats = debounce(() => ctx.onStats?.(computeWordStats(ta.value, false)), 180);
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
    getWordStats: () => computeWordStats(ta.value, false),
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

export async function pdfView(ctx, data, note = "") {
  let currentPath = ctx.path;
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
      <input class="find" placeholder="Find in document" spellcheck="false">
      <button class="icon-btn small" data-a="find-prev" title="Previous match (Shift+Enter)">‹</button>
      <button class="icon-btn small" data-a="find-next" title="Next match (Enter)">›</button>
      <button class="icon-btn small" data-a="find-clear" title="Clear find">×</button>
      <span class="find-count"></span>
    </div>
    <div class="pdf-area"><div class="pdf-container"><div class="pdfViewer"></div></div></div>
  </div>`);
  ctx.el.appendChild(wrap);
  const container = wrap.querySelector(".pdf-container");
  const eventBus = new V.EventBus();
  const linkService = new V.PDFLinkService({ eventBus, externalLinkTarget: V.LinkTarget.BLANK });
  const findController = new V.PDFFindController({ eventBus, linkService });
  const pdfViewer = new V.PDFViewer({ container, eventBus, linkService, findController, removePageBorders: false });
  linkService.setViewer(pdfViewer);

  const base = new URL("./vendor/pdfjs/", import.meta.url).href;
  const task = lib.getDocument({ data, cMapUrl: base + "cmaps/", cMapPacked: true, standardFontDataUrl: base + "standard_fonts/", isEvalSupported: false });
  const doc = await task.promise;
  pdfViewer.setDocument(doc);
  linkService.setDocument(doc, null);

  const pageInput = wrap.querySelector(".page-input");
  const zoomSel = wrap.querySelector(".zoom");
  const findCount = wrap.querySelector(".find-count");
  const find = wrap.querySelector(".find");
  wrap.querySelector(".page-count").textContent = doc.numPages;
  eventBus.on("pagesinit", () => { pdfViewer.currentScaleValue = "page-width"; });
  eventBus.on("pagechanging", (e) => { pageInput.value = e.pageNumber; });
  eventBus.on("scalechanging", (e) => {
    const v = e.presetValue || String(Math.round(e.scale * 100) / 100);
    if (![...zoomSel.options].some((o) => o.value === v)) {
      zoomSel.querySelector(".custom")?.remove();
      zoomSel.appendChild(h(`<option class="custom" value="${v}">${Math.round(e.scale * 100)}%</option>`));
    }
    zoomSel.value = v;
  });
  eventBus.on("updatefindmatchescount", ({ matchesCount }) => {
    const total = matchesCount.total || 0;
    const current = matchesCount.current || 0;
    findCount.textContent = total ? `${current}/${total}` : "";
    ctx.onFindCount?.({ current, total });
  });

  const dispatchFind = (query, { again = false, prev = false } = {}) => {
    const q = String(query || "");
    if (!q) {
      findCount.textContent = "";
      ctx.onFindCount?.({ current: 0, total: 0 });
      eventBus.dispatch("find", {
        source: null, type: "", query: "",
        caseSensitive: false, entireWord: false, highlightAll: false, findPrevious: false, matchDiacritics: false,
      });
      return;
    }
    eventBus.dispatch("find", {
      source: null, type: again ? "again" : "", query: q,
      caseSensitive: false, entireWord: false, highlightAll: true, findPrevious: prev, matchDiacritics: false,
    });
  };

  const doFind = (again = false, prev = false) => dispatchFind(find.value, { again, prev });

  pageInput.addEventListener("change", () => { pdfViewer.currentPageNumber = Math.min(doc.numPages, Math.max(1, +pageInput.value || 1)); });
  zoomSel.addEventListener("change", () => { pdfViewer.currentScaleValue = zoomSel.value; });
  wrap.querySelector("[data-a=prev]").onclick = () => pdfViewer.previousPage();
  wrap.querySelector("[data-a=next]").onclick = () => pdfViewer.nextPage();
  wrap.querySelector("[data-a=in]").onclick = () => pdfViewer.increaseScale();
  wrap.querySelector("[data-a=out]").onclick = () => pdfViewer.decreaseScale();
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
    if (document.querySelector(".modal-backdrop")) return;
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    if (e.key === "+" || e.key === "=") {
      e.preventDefault();
      pdfViewer.increaseScale();
    } else if (e.key === "-" || e.key === "_") {
      e.preventDefault();
      pdfViewer.decreaseScale();
    } else if (e.key === "0") {
      e.preventDefault();
      pdfViewer.currentScaleValue = "page-width";
    }
  };
  document.addEventListener("keydown", onPdfKey);

  ctx.setStatus(`${doc.numPages} page${doc.numPages === 1 ? "" : "s"}`);

  return {
    canEdit: false,
    setPath(newPath) { currentPath = newPath; },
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
      document.removeEventListener("keydown", onPdfKey);
      pdfViewer.cleanup?.();
      doc.destroy();
    },
  };
}

// ------------------------------------------------------------------ DOCX (lazy-loaded docx-preview + jszip)

let docxLoadPromise = null;
function loadScript(src) {
  return new Promise((resolve, reject) => {
    const s = document.createElement("script");
    s.src = src;
    s.async = false;
    s.onload = () => resolve();
    s.onerror = () => reject(new Error(`Failed to load ${src}`));
    document.head.appendChild(s);
  });
}

function loadDocxLibs() {
  if (window.JSZip && window.docx) return Promise.resolve();
  if (!docxLoadPromise) {
    docxLoadPromise = loadScript("vendor/jszip.min.js")
      .then(() => loadScript("vendor/docx-preview.min.js"))
      .catch((err) => {
        docxLoadPromise = null;
        throw err;
      });
  }
  return docxLoadPromise;
}

async function docxView(ctx) {
  let currentPath = ctx.path;
  const wrap = h(`<div class="doc-wrap">
    <div class="sub-toolbar"><span class="note-badge">Preview</span><span class="muted">Word documents are read-only here — use “Open externally” to edit.</span></div>
    <div class="docx-scroll"><div class="docx-host"><div class="empty-state"><div class="spinner"></div><p>Loading document viewer…</p></div></div></div>
  </div>`);
  ctx.el.appendChild(wrap);
  const host = wrap.querySelector(".docx-host");
  const [, data] = await Promise.all([loadDocxLibs(), readBytes(ctx)]);
  host.replaceChildren();
  await window.docx.renderAsync(data, host, null, {
    className: "docx", inWrapper: true, breakPages: true, ignoreLastRenderedPageBreak: true,
    experimental: true, renderHeaders: true, renderFooters: true, renderFootnotes: true, useBase64URL: true,
  });
  const finder = createDomFinder(() => host, ctx.onFindCount);
  return {
    canEdit: false,
    setPath(newPath) { currentPath = newPath; },
    find: (q, opts) => finder.find(q, opts),
    clearFind: () => finder.clear(),
  };
}

// ------------------------------------------------------------------ Spreadsheets (Pure Rust via read_sheet / write_sheet)

const MAX_ROWS = 2000, MAX_COLS = 200;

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
  const data = await invoke("read_sheet", { root: ctx.root, path: currentPath });
  const writable = !!data?.writable;
  const format = String(data?.format || extOf(currentPath) || "").toUpperCase();
  const truncated = !!data?.truncated;
  const canEditCell = ctx.edit && writable;
  const sheets = data?.sheets?.length ? data.sheets : [{ name: "Sheet1", rows: 0, cols: 0, cells: [] }];

  // Index sparse cells per sheet: Map("r,c" -> { r, c, value, formula, kind })
  const cellMaps = sheets.map((s) => {
    const m = new Map();
    for (const cell of s.cells || []) {
      m.set(`${cell.r},${cell.c}`, cell);
    }
    return m;
  });
  const edits = new Map(); // sheetIndex -> Map("r,c" -> rawValueString)

  const badge = canEditCell
    ? `<span class="note-badge edit">Editing</span><span class="muted">Click a cell to change it. Ctrl+S saves.</span>`
    : !writable
      ? `<span class="note-badge">Read-only</span><span class="muted">${esc(format || "Legacy")} spreadsheets are view-only — use “Open externally” to edit.</span>`
      : `<span class="muted">${sheets.length} sheet${sheets.length > 1 ? "s" : ""}</span>`;

  const wrap = h(`<div class="sheet-wrap">
    <div class="sub-toolbar">${badge}</div>
    <div class="sheet-scroll"></div>
    <div class="sheet-tabs"></div>
  </div>`);
  ctx.el.appendChild(wrap);
  const scroll = wrap.querySelector(".sheet-scroll");
  const tabs = wrap.querySelector(".sheet-tabs");
  let active = 0;

  const cellDisplay = (si, r, c) => {
    const edited = edits.get(si)?.get(`${r},${c}`);
    if (edited !== undefined) {
      const isFormula = edited.startsWith("=");
      const isNum = !isFormula && edited.trim() !== "" && !isNaN(Number(edited));
      return {
        txt: edited,
        rawEdit: edited,
        cls: (isNum ? "num " : "") + (isFormula ? "formula" : ""),
        title: "",
      };
    }
    const cell = cellMaps[si]?.get(`${r},${c}`);
    if (!cell) return { txt: "", rawEdit: "", cls: "", title: "" };
    let txt = cell.value ?? "";
    const formulaOnly = cell.formula && txt === "";
    if (formulaOnly) txt = "=" + cell.formula;
    const isNum = cell.kind === "number";
    const isErr = cell.kind === "error";
    const cls = (isNum ? "num " : "") + (isErr ? "err " : "") + (formulaOnly || cell.formula ? "formula" : "");
    const title = cell.formula ? (cell.formula.startsWith("=") ? cell.formula : "=" + cell.formula) : "";
    const rawEdit = cell.formula ? title : txt;
    return { txt, rawEdit, cls, title };
  };

  const draw = () => {
    const sheet = sheets[active];
    const maxR = Math.min(Math.max(sheet.rows || 0, 1) - 1, MAX_ROWS - 1);
    const maxC = Math.min(Math.max((sheet.cols || 0) - 1, canEditCell ? 8 : 0), MAX_COLS - 1);
    const extra = canEditCell ? 20 : 0;

    let html = `<table class="grid"><thead><tr><th class="corner"></th>`;
    for (let c = 0; c <= maxC; c++) html += `<th>${colLabel(c)}</th>`;
    html += `</tr></thead><tbody>`;
    for (let r = 0; r <= maxR + extra; r++) {
      html += `<tr><th>${r + 1}</th>`;
      for (let c = 0; c <= maxC; c++) {
        const { txt, cls, title } = cellDisplay(active, r, c);
        const titleAttr = title ? ` title="${esc(title)}"` : "";
        html += `<td class="${cls}" data-r="${r}" data-c="${c}"${titleAttr}${canEditCell ? ' contenteditable="plaintext-only"' : ""}>${esc(txt)}</td>`;
      }
      html += `</tr>`;
    }
    html += `</tbody></table>`;
    if (truncated || (sheet.rows || 0) >= MAX_ROWS || (sheet.cols || 0) >= MAX_COLS) {
      html += `<p class="muted pad">Showing the first ${MAX_ROWS} rows and ${MAX_COLS} columns.</p>`;
    }
    scroll.innerHTML = html;
    tabs.innerHTML = sheets.map((s, i) => `<button class="${i === active ? "active" : ""}" data-i="${i}">${esc(s.name)}</button>`).join("");
    tabs.querySelectorAll("button").forEach((b) => (b.onclick = () => { active = +b.dataset.i; clearCellFind(); draw(); }));
  };
  draw();

  if (canEditCell) {
    scroll.addEventListener("focusin", (e) => {
      const td = e.target.closest("td[data-r]");
      if (!td) return;
      const cell = cellMaps[active]?.get(`${+td.dataset.r},${+td.dataset.c}`);
      const edited = edits.get(active)?.get(`${+td.dataset.r},${+td.dataset.c}`);
      if (edited === undefined && cell?.formula) {
        td.textContent = cell.formula.startsWith("=") ? cell.formula : "=" + cell.formula;
      }
    });
    scroll.addEventListener("focusout", (e) => {
      const td = e.target.closest("td[data-r]");
      if (!td) return;
      const r = +td.dataset.r;
      const c = +td.dataset.c;
      const val = td.textContent;
      const { rawEdit } = cellDisplay(active, r, c);
      if (val === rawEdit) {
        const edited = edits.get(active)?.get(`${r},${c}`);
        const cell = cellMaps[active]?.get(`${r},${c}`);
        if (edited === undefined && cell?.formula && cell.value !== "") td.textContent = cell.value;
        return;
      }
      if (!edits.has(active)) edits.set(active, new Map());
      edits.get(active).set(`${r},${c}`, val);
      const isFormula = val.startsWith("=");
      td.classList.toggle("num", !isFormula && val.trim() !== "" && !isNaN(Number(val)));
      td.classList.toggle("formula", isFormula);
      td.title = isFormula ? val : "";
      ctx.onDirty(true);
    });
    scroll.addEventListener("keydown", (e) => {
      const td = e.target.closest("td[data-r]");
      if (!td) return;
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        const r = +td.dataset.r;
        const c = +td.dataset.c;
        const nr = e.key === "Enter" ? r + (e.shiftKey ? -1 : 1) : r;
        const nc = e.key === "Tab" ? c + (e.shiftKey ? -1 : 1) : c;
        scroll.querySelector(`td[data-r="${nr}"][data-c="${nc}"]`)?.focus();
      } else if (e.key === "Escape") td.blur();
    });
  }

  // Class-based cell finder so contenteditable cells never get polluted by <mark> tags
  let lastQuery = "";
  let hitCells = [];
  let hitIdx = -1;
  const emitFind = () => {
    const res = { current: hitCells.length ? hitIdx + 1 : 0, total: hitCells.length };
    ctx.onFindCount?.(res);
    return res;
  };
  const clearCellFind = () => {
    lastQuery = "";
    for (const td of hitCells) td.classList.remove("nd-cell-hit", "nd-cell-active");
    hitCells = [];
    hitIdx = -1;
    return emitFind();
  };
  const setActiveCell = (idx) => {
    if (!hitCells.length) { hitIdx = -1; return; }
    if (hitIdx >= 0 && hitCells[hitIdx]) hitCells[hitIdx].classList.remove("nd-cell-active");
    hitIdx = ((idx % hitCells.length) + hitCells.length) % hitCells.length;
    const el = hitCells[hitIdx];
    el.classList.add("nd-cell-active");
    try { el.scrollIntoView({ behavior: "smooth", block: "center", inline: "center" }); } catch { /* ignore */ }
  };
  const findCells = (query, opts) => {
    const { forward, again } = normalizeFindOpts(opts);
    const q = String(query || "");
    if (!q) return clearCellFind();
    if (again && q === lastQuery && hitCells.length) {
      setActiveCell(hitIdx + (forward ? 1 : -1));
      return emitFind();
    }
    clearCellFind();
    lastQuery = q;
    const ql = q.toLowerCase();
    scroll.querySelectorAll("td[data-r]").forEach((td) => {
      if (td.textContent.toLowerCase().includes(ql)) {
        td.classList.add("nd-cell-hit");
        hitCells.push(td);
      }
    });
    if (hitCells.length) setActiveCell(forward ? 0 : hitCells.length - 1);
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
      // Commit edits into local sparse maps so subsequent sheet switches & draws stay accurate
      for (const [si, cellMap] of edits.entries()) {
        const map = cellMaps[si];
        const s = sheets[si];
        for (const [rc, val] of cellMap.entries()) {
          const [r, c] = rc.split(",").map(Number);
          if (r + 1 > (s.rows || 0)) s.rows = r + 1;
          if (c + 1 > (s.cols || 0)) s.cols = c + 1;
          if (val === "") {
            map.delete(rc);
          } else if (val.startsWith("=")) {
            map.set(rc, { r, c, value: "", formula: val.slice(1), kind: "string" });
          } else {
            const isNum = val.trim() !== "" && !isNaN(Number(val));
            const low = val.trim().toLowerCase();
            const kind = isNum ? "number" : (low === "true" || low === "false" ? "bool" : "string");
            map.set(rc, { r, c, value: val, formula: null, kind });
          }
        }
      }
      edits.clear();
      ctx.onDirty(false);
      return true;
    },
  };
}

// ------------------------------------------------------------------ PPTX (pptx-browser)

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
  let renderer = null;
  let observer = null;

  async function hifi() {
    try {
      wrap.querySelector(".slide-info").textContent = "Converting with LibreOffice…";
      const buf = await invoke("convert_to_pdf", { root: ctx.root, path: currentPath });
      cleanup();
      ctx.el.replaceChildren();
      Object.assign(ctrl, await pdfView({ ...ctx, path: currentPath }, new Uint8Array(buf), "LibreOffice preview"));
    } catch (e) {
      toast(String(e), "error");
      wrap.querySelector(".slide-info").textContent = "";
    }
  }
  function cleanup() { observer?.disconnect(); renderer?.destroy?.(); }

  const ctrl = {
    canEdit: false,
    setPath(newPath) { currentPath = newPath; },
    destroy: () => cleanup(),
  };
  try {
    const { PptxRenderer } = await import("./vendor/pptx-browser/index.js");
    renderer = new PptxRenderer();
    await renderer.load(await readBytes(ctx));
    const n = renderer.slideCount;
    wrap.querySelector(".slide-info").textContent = `${n} slide${n === 1 ? "" : "s"}`;
    ctx.setStatus(`${n} slides`);
    // Render lazily as slides scroll into view.
    observer = new IntersectionObserver((entries) => {
      for (const en of entries) {
        if (!en.isIntersecting || en.target.dataset.done) continue;
        en.target.dataset.done = "1";
        const canvas = en.target.querySelector("canvas");
        renderer.renderSlide(+en.target.dataset.i, canvas, 1600).catch((err) => {
          en.target.innerHTML = `<div class="slide-err">Slide ${+en.target.dataset.i + 1} could not be rendered: ${esc(err.message || err)}</div>`;
        });
      }
    }, { root: list, rootMargin: "600px" });
    for (let i = 0; i < n; i++) {
      const card = h(`<div class="slide-card" data-i="${i}"><canvas></canvas><span class="slide-no">${i + 1}</span></div>`);
      list.appendChild(card);
      observer.observe(card);
    }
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
