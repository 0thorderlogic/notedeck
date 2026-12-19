// LaTeX notes: a source editor with syntax highlighting on the left and the
// compiled PDF on the right. Compilation runs in Rust (`latex_compile`) on a
// private copy of the buffer, so the PDF updates without saving.

import { invoke, esc, h, icon, toast, confirmBox } from "./util.js";
import { pdfView, dragGutter, createTextareaFinder } from "./viewers.js";

const QUICK_DELAY = 900; // ms after the last keystroke

// ------------------------------------------------------------------ toolbar snippets

/** `before`/`after` wrap the selection (or `ph`); `block` starts on a fresh line. */
export const LATEX_TOOLS = [
  { icon: "bold", title: "Bold (Ctrl+B)", key: "b", before: "\\textbf{", after: "}", ph: "bold" },
  { icon: "italic", title: "Italic (Ctrl+I)", key: "i", before: "\\textit{", after: "}", ph: "italic" },
  { icon: "heading", title: "Section", before: "\\section{", after: "}", ph: "Title", block: true },
  { icon: "list", title: "Bullet list", before: "\\begin{itemize}\n  \\item ", after: "\n\\end{itemize}", ph: "", block: true },
  { sep: true },
  { text: "x²", title: "Inline math (Ctrl+M)", key: "m", before: "$", after: "$", ph: "x^2" },
  { text: "∑", title: "Equation", before: "\\begin{equation}\n  ", after: "\n  \\label{eq:}\n\\end{equation}", ph: "E = mc^2", block: true },
  { text: "fig", title: "Figure", before: "\\begin{figure}[ht]\n  \\centering\n  \\includegraphics[width=0.7\\linewidth]{", after: "}\n  \\caption{Caption}\n  \\label{fig:}\n\\end{figure}", ph: "image.png", block: true },
  { text: "tbl", title: "Table", before: "\\begin{table}[ht]\n  \\centering\n  \\begin{tabular}{lll}\n    \\hline\n    ", after: " & B & C \\\\\n    \\hline\n    1 & 2 & 3 \\\\\n    \\hline\n  \\end{tabular}\n  \\caption{Caption}\n  \\label{tab:}\n\\end{table}", ph: "A", block: true },
  { sep: true },
  { text: "cite", title: "Citation", before: "\\cite{", after: "}", ph: "key" },
  { text: "ref", title: "Reference", before: "\\ref{", after: "}", ph: "label" },
];

function applyTex(ta, t) {
  const { selectionStart: s, selectionEnd: e, value: v } = ta;
  const sel = v.slice(s, e) || t.ph;
  let lead = "";
  if (t.block && s > 0 && v[s - 1] !== "\n") lead = "\n";
  const text = lead + t.before + sel + t.after;
  ta.setRangeText(text, s, e, "end");
  const a = s + lead.length + t.before.length;
  ta.setSelectionRange(a, a + sel.length);
  ta.focus();
  ta.dispatchEvent(new Event("input"));
}

// ------------------------------------------------------------------ syntax highlighting

const MATH_ENVS = /^(equation|align|gather|multline|eqnarray|displaymath|math|flalign|alignat)\*?$/;

const TOKEN_RE = /(%.*$)|(\\(?:begin|end)\s*\{[^}]*\})|(\\[a-zA-Z@]+\*?)|(\\.)|(\$\$|\$)|([{}[\]])|([^%\\${}[\]]+)/g;

/**
 * Highlight one line of LaTeX. `math` is the closing delimiter while inside
 * math ("$", "$$", "\\)", "\\]" or "env:<name>"), carried from line to line.
 */
export function highlightLine(line, math) {
  let html = "";
  TOKEN_RE.lastIndex = 0;
  let m;
  while ((m = TOKEN_RE.exec(line)) !== null) {
    if (m[0] === "") { TOKEN_RE.lastIndex++; continue; }
    const [all, comment, env, cmd, escp, dollar, brace] = m;
    const mc = math ? " m" : "";
    if (comment) html += `<span class="c">${esc(comment)}</span>`;
    else if (env) {
      const em = /^\\(begin|end)\s*\{([^}]*)\}$/.exec(env);
      const name = em[2];
      html += `<span class="k">\\${em[1]}</span><span class="b">{</span><span class="e">${esc(name)}</span><span class="b">}</span>`;
      if (MATH_ENVS.test(name)) math = em[1] === "begin" ? `env:${name}` : (math === `env:${name}` ? null : math);
    } else if (cmd) html += `<span class="k${mc}">${esc(cmd)}</span>`;
    else if (escp) {
      if (escp === "\\(" || escp === "\\[") { html += `<span class="d">${esc(escp)}</span>`; if (!math) math = escp === "\\(" ? "\\)" : "\\]"; }
      else if (escp === "\\)" || escp === "\\]") { html += `<span class="d">${esc(escp)}</span>`; if (math === escp) math = null; }
      else html += `<span class="k${mc}">${esc(escp)}</span>`;
    } else if (dollar) {
      html += `<span class="d">${dollar}</span>`;
      if (!math) math = dollar;
      else if (math === dollar) math = null;
    } else if (brace) html += `<span class="b${mc}">${esc(brace)}</span>`;
    else html += math ? `<span class="m">${esc(all)}</span>` : esc(all);
  }
  return { html, math };
}

/**
 * Incremental highlighter for the overlay: one block per source line. On each
 * update only lines that changed are re-rendered, plus following lines while
 * the math state at their start differs, so typing cost doesn't grow with the
 * size of the file.
 */
export function createHighlighter(host) {
  let lines = []; // { text, start (math state at line start), end, done, el }
  let errors = new Set();
  const filler = h(`<div class="ln filler"> </div>`); // room for the textarea's last line
  host.replaceChildren(filler);

  const render = (rec, i) => {
    const { html, math } = highlightLine(rec.text, rec.start);
    rec.end = math;
    rec.el.innerHTML = html;
    rec.el.classList.toggle("err", errors.has(i + 1));
  };

  return {
    update(text) {
      const next = text.split("\n");
      let p = 0;
      while (p < lines.length && p < next.length && lines[p].text === next[p]) p++;
      let sfx = 0;
      while (sfx < lines.length - p && sfx < next.length - p && lines[lines.length - 1 - sfx].text === next[next.length - 1 - sfx]) sfx++;
      const added = next.slice(p, next.length - sfx).map((t) => ({ text: t, start: null, end: null, done: false, el: document.createElement("div") }));
      for (const r of added) r.el.className = "ln";
      const removed = lines.splice(p, lines.length - sfx - p, ...added);
      for (const r of removed) r.el.remove();
      const frag = document.createDocumentFragment();
      for (const r of added) frag.appendChild(r.el);
      host.insertBefore(frag, lines[p + added.length]?.el || filler);
      // Re-highlight the new lines and ripple the math state forward as needed.
      for (let i = p; i < lines.length; i++) {
        const start = i > 0 ? lines[i - 1].end : null;
        const r = lines[i];
        // Past the edited lines, stop once a line starts in the same state as before.
        if (i >= p + added.length && r.done && r.start === start) break;
        r.start = start;
        render(r, i);
        r.done = true;
      }
    },
    setErrors(set) {
      errors = set;
      lines.forEach((r, i) => r.el.classList.toggle("err", errors.has(i + 1)));
    },
    /** Element of 1-based `line`, for scrolling. */
    lineEl: (line) => lines[line - 1]?.el || null,
  };
}

// ------------------------------------------------------------------ editor helpers

const PAIRS = { "{": "}", "[": "]", "$": "$" };

function lineStartOffset(text, line) {
  let off = 0;
  for (let i = 1; i < line && off !== -1; i++) {
    off = text.indexOf("\n", off);
    if (off === -1) return text.length;
    off++;
  }
  return off;
}

function lineOf(text, offset) {
  let n = 1;
  for (let i = 0; i < offset; i++) if (text.charCodeAt(i) === 10) n++;
  return n;
}

function handleEditKeys(e, ta) {
  const { selectionStart: s, selectionEnd: en, value: v } = ta;
  const next = v[s];
  const prev = v[s - 1];
  if (e.ctrlKey || e.metaKey || e.altKey) return false;
  if (e.key === "Tab") {
    ta.setRangeText("  ", s, en, "end");
    return true;
  }
  // Type over an auto-inserted closer.
  if ((e.key === "}" || e.key === "]" || e.key === "$") && s === en && next === e.key && prev !== "\\") {
    if (e.key !== "$" || (v.slice(0, s).split("$").length % 2 === 0)) {
      ta.setSelectionRange(s + 1, s + 1);
      return "move";
    }
  }
  if (PAIRS[e.key] && prev !== "\\") {
    const close = PAIRS[e.key];
    if (s !== en) {
      ta.setRangeText(e.key + v.slice(s, en) + close, s, en, "end");
      ta.setSelectionRange(s + 1, en + 1);
      return true;
    }
    // Only auto-close before whitespace / closers / end of text.
    if (next === undefined || /[\s})\]$,.]/.test(next)) {
      if (e.key === "$" && /\w/.test(prev || "")) return false;
      ta.setRangeText(e.key + close, s, en, "end");
      ta.setSelectionRange(s + 1, s + 1);
      return true;
    }
    return false;
  }
  if (e.key === "Backspace" && s === en && s > 0 && PAIRS[prev] && next === PAIRS[prev] && v[s - 2] !== "\\") {
    ta.setRangeText("", s - 1, s + 1, "end");
    return true;
  }
  if (e.key === "Enter" && s === en) {
    const ls = v.lastIndexOf("\n", s - 1) + 1;
    const lineText = v.slice(ls, s);
    const indent = /^\s*/.exec(lineText)[0];
    const m = /\\begin\{([^}]+)\}(?:\[[^\]]*\]|\{[^}]*\})*\s*$/.exec(lineText);
    if (m && s === (v.indexOf("\n", s) === -1 ? v.length : v.indexOf("\n", s))) {
      const env = m[1];
      // Skip if this environment is already closed further down at the same nesting.
      const rest = v.slice(s);
      const opens = (rest.match(new RegExp(`\\\\begin\\{${env.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\}`, "g")) || []).length;
      const closes = (rest.match(new RegExp(`\\\\end\\{${env.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\}`, "g")) || []).length;
      const inner = env === "itemize" || env === "enumerate" ? `${indent}  \\item ` : `${indent}  `;
      if (closes > opens) {
        ta.setRangeText("\n" + inner, s, s, "end");
      } else {
        ta.setRangeText("\n" + inner + "\n" + indent + `\\end{${env}}`, s, s, "start");
        const c = s + 1 + inner.length;
        ta.setSelectionRange(c, c);
      }
      return true;
    }
    if (indent) {
      const item = /^\s*\\item\b/.test(lineText) && lineText.trim() !== "\\item" ? "\\item " : "";
      ta.setRangeText("\n" + indent + item, s, s, "end");
      return true;
    }
  }
  return false;
}

// ------------------------------------------------------------------ problems panel

function problemsPanel(onPick) {
  const el = h(`<div class="tex-problems" hidden>
    <div class="tex-problems-head">
      <button class="tex-problems-toggle" title="Show or hide problems"><span class="tex-count"></span></button>
      <span class="grow"></span>
      <button class="btn small" data-a="log">Show log</button>
    </div>
    <ul class="tex-problems-list"></ul>
    <pre class="tex-log" hidden></pre>
  </div>`);
  const list = el.querySelector(".tex-problems-list");
  const count = el.querySelector(".tex-count");
  const logEl = el.querySelector(".tex-log");
  const logBtn = el.querySelector("[data-a=log]");
  let items = [];
  el.querySelector(".tex-problems-toggle").onclick = () => el.classList.toggle("collapsed");
  logBtn.onclick = () => {
    logEl.hidden = !logEl.hidden;
    logBtn.textContent = logEl.hidden ? "Show log" : "Hide log";
    if (!logEl.hidden) logEl.scrollTop = logEl.scrollHeight;
  };
  list.addEventListener("click", (e) => {
    const li = e.target.closest("li[data-i]");
    if (li) onPick(items[+li.dataset.i]);
  });
  return {
    el,
    show(diags, log) {
      items = diags || [];
      logEl.textContent = log || "";
      const errs = items.filter((d) => d.severity === "error").length;
      const warns = items.length - errs;
      el.hidden = !items.length && !log;
      el.classList.toggle("has-errors", errs > 0);
      count.innerHTML = items.length
        ? `${errs ? `<span class="tex-err-n">${icon("x")}${errs} error${errs === 1 ? "" : "s"}</span>` : ""}${warns ? `<span class="tex-warn-n">${warns} warning${warns === 1 ? "" : "s"}</span>` : ""}`
        : `<span class="muted">No problems</span>`;
      if (errs) el.classList.remove("collapsed");
      list.innerHTML = items.map((d, i) => {
        const where = d.file ? `${esc(d.file)}${d.line ? `:${d.line}` : ""}` : (d.line ? `line ${d.line}` : "");
        const clickable = d.line && (d.path || !d.file);
        return `<li data-i="${i}" class="${d.severity} ${clickable ? "go" : ""}"><span class="sev">${d.severity === "error" ? "✕" : "!"}</span><span class="msg">${esc(d.message)}</span><span class="where">${where}</span></li>`;
      }).join("");
    },
  };
}

// ------------------------------------------------------------------ PDF pane

async function makePdfPane(ctx, mount, getState) {
  const pdf = await pdfView(ctx, null, "", { mount, compact: true });
  pdf.setPlaceholder("Compiling…");
  const exportBtn = h(`<button class="btn small" title="Save the PDF next to the .tex file">${icon("import")}<span>Export PDF</span></button>`);
  exportBtn.disabled = true;
  pdf.extraSlot.appendChild(exportBtn);
  exportBtn.onclick = async () => {
    const { job, main } = getState();
    if (!job) return;
    try {
      let r = await invoke("latex_export", { root: ctx.root, main, job, overwrite: false });
      if (!r.written) {
        const ok = await confirmBox("Replace PDF?", `“${r.path}” already exists. Replace it with the compiled PDF?`, "Replace");
        if (!ok) return;
        r = await invoke("latex_export", { root: ctx.root, main, job, overwrite: true });
      }
      toast(`Exported ${r.path}`);
    } catch (e) { toast(`Export failed: ${e}`, "error"); }
  };
  return { pdf, exportBtn };
}

async function loadPdf(pdf, job) {
  const buf = await invoke("latex_pdf", { job });
  return pdf.reload(new Uint8Array(buf));
}

const FIRST_RUN_TEXT = "Downloading LaTeX packages (first time only, may take a few minutes)…";
let firstRun = null; // Promise<boolean>, asked once per app session

function firstRunPending() {
  firstRun ??= invoke("latex_first_run").catch(() => false);
  return firstRun;
}

function chip(el, state, text) {
  el.className = `tex-chip ${state}`;
  el.textContent = text;
  el.title = text;
}

/** SyncTeX: Ctrl+click in the PDF → source location. */
function wireInverseSearch(ctx, pdf, getJob, onLocation) {
  pdf.el.addEventListener("click", async (e) => {
    if (!(e.ctrlKey || e.metaKey)) return;
    const viewer = pdf.getViewer();
    const pageEl = e.target.closest?.(".page[data-page-number]");
    const job = getJob();
    if (!viewer || !pageEl || !job) return;
    e.preventDefault();
    e.stopPropagation();
    const page = +pageEl.dataset.pageNumber;
    const pv = viewer.getPageView(page - 1);
    const r = pageEl.getBoundingClientRect();
    const [x, y] = pv.viewport.convertToPdfPoint(e.clientX - r.left - pageEl.clientLeft, e.clientY - r.top - pageEl.clientTop);
    const pageH = pv.pdfPage.view[3];
    try {
      const loc = await invoke("latex_inverse", { root: ctx.root, job, page, x, y: pageH - y });
      if (loc) onLocation(loc);
      else toast("No source line found there");
    } catch (err) { toast(String(err), "error"); }
  }, true);
}

/** SyncTeX: show a source line in the PDF and flash a marker there. */
async function forwardSearch(ctx, pdf, job, path, line) {
  const viewer = pdf.getViewer();
  if (!viewer || !job) return;
  let loc;
  try { loc = await invoke("latex_forward", { root: ctx.root, job, path, line }); } catch (e) { toast(String(e), "error"); return; }
  if (!loc) { toast("This line has no position in the PDF"); return; }
  const pv = viewer.getPageView(loc.page - 1);
  if (!pv) return;
  const pageH = pv.pdfPage.view[3];
  const top = pageH - loc.y; // PDF user space has its origin at the bottom-left
  viewer.scrollPageIntoView({ pageNumber: loc.page, destArray: [null, { name: "XYZ" }, null, Math.min(pageH, top + 60), null], allowNegativeOffset: true });
  const [ax, ay] = pv.viewport.convertToViewportPoint(loc.x, top);
  const [bx, by] = pv.viewport.convertToViewportPoint(loc.x + Math.max(loc.width, 20), top - loc.height);
  const mark = h(`<div class="synctex-mark"></div>`);
  Object.assign(mark.style, { left: `${Math.min(ax, bx) - 3}px`, top: `${Math.min(ay, by) - 3}px`, width: `${Math.abs(bx - ax) + 6}px`, height: `${Math.abs(by - ay) + 6}px` });
  pv.div.appendChild(mark);
  setTimeout(() => mark.remove(), 1600);
}

// ------------------------------------------------------------------ view mode

export async function latexView(ctx) {
  let currentPath = ctx.path;
  let state = { job: null, main: currentPath };
  let destroyed = false;
  const wrap = h(`<div class="tex-view"><div class="tex-view-pdf"></div></div>`);
  ctx.el.appendChild(wrap);
  const { pdf, exportBtn } = await makePdfPane(ctx, wrap.querySelector(".tex-view-pdf"), () => state);
  const status = h(`<span class="tex-chip"></span>`);
  const recompile = h(`<button class="icon-btn" title="Recompile">${icon("refresh")}</button>`);
  pdf.extraSlot.prepend(status, recompile);
  const problems = problemsPanel((d) => {
    if (d.line) ctx.openFile?.(d.path || currentPath, d.line);
  });
  wrap.appendChild(problems.el);

  async function run() {
    chip(status, "busy", (await firstRunPending()) ? FIRST_RUN_TEXT : "Compiling…");
    let r;
    try {
      const content = await invoke("read_text", { root: ctx.root, path: currentPath });
      r = await invoke("latex_compile", { root: ctx.root, path: currentPath, content, full: true });
    } catch (e) {
      if (destroyed) return;
      chip(status, "fail", "Failed");
      problems.show([{ severity: "error", message: String(e), file: "", line: null, path: null }], "");
      pdf.setPlaceholder(String(e));
      return;
    }
    if (r.engine === "tectonic") firstRun = Promise.resolve(false);
    if (destroyed || r.cancelled) return;
    state = { job: r.job, main: r.main };
    problems.show(r.diagnostics, r.log);
    if (r.has_pdf) {
      await loadPdf(pdf, r.job).catch((e) => pdf.setPlaceholder(String(e)));
      exportBtn.disabled = false;
    } else pdf.setPlaceholder("No PDF — see the problems below.");
    chip(status, r.ok ? "ok" : "fail", `${r.engine} · ${(r.ms / 1000).toFixed(1)}s`);
  }
  recompile.onclick = run;
  wireInverseSearch(ctx, pdf, () => state.job, (loc) => ctx.openFile?.(loc.path, loc.line));
  run();

  return {
    canEdit: true,
    setPath(p) { currentPath = p; },
    find: (q, o) => pdf.find(q, o),
    clearFind: () => pdf.clearFind(),
    destroy() {
      destroyed = true;
      if (state.job) invoke("latex_cancel", { job: state.job }).catch(() => {});
      pdf?.destroy();
    },
  };
}

// ------------------------------------------------------------------ edit mode

export async function latexEditor(ctx) {
  let currentPath = ctx.path;
  const text = await invoke("read_text", { root: ctx.root, path: currentPath });
  let original = text;
  let destroyed = false;
  let state = { job: null, main: currentPath, redirected: false };
  let last = null; // { content, full, settled }
  let seq = 0;
  let timer = null;
  let errorLines = new Set();
  let hasPdf = false;
  let pdf = null;
  let exportBtn = null;

  const wrap = h(`<div class="split tex-split">
    <div class="split-edit">
      <div class="edit-tools">
        ${LATEX_TOOLS.map((t, i) => t.sep ? `<span class="sep"></span>` : `<button class="icon-btn ${t.text ? "tex-btn" : ""}" data-t="${i}" title="${esc(t.title)}">${t.icon ? icon(t.icon) : esc(t.text)}</button>`).join("")}
        <span class="grow"></span>
        <button class="icon-btn tex-btn" data-a="wrap">Wrap</button>
        <span class="tex-chip"></span>
        <button class="icon-btn" data-a="sync" title="Show this line in the PDF (Ctrl+J)">${icon("arrowRight")}</button>
        <button class="btn small primary" data-a="compile" title="Compile now (Ctrl+Enter)">Compile</button>
      </div>
      <div class="tex-edit-area">
        <div class="tex-hl" aria-hidden="true"><div class="tex-hl-lines"></div></div>
        <textarea class="editor tex-input" spellcheck="false" autocomplete="off" autocapitalize="off"></textarea>
      </div>
    </div>
    <div class="split-gutter"></div>
    <div class="split-preview"></div>
  </div>`);
  const ta = wrap.querySelector("textarea");
  const hl = wrap.querySelector(".tex-hl");
  const editArea = wrap.querySelector(".tex-edit-area");
  const wrapBtn = wrap.querySelector("[data-a=wrap]");
  const setWrap = (on) => {
    editArea.classList.toggle("wrap", on);
    wrapBtn.classList.toggle("active", on);
    wrapBtn.title = on ? "Wrapping long lines (no colours). Click for coloured, unwrapped lines." : "Wrap long lines (shows plain text)";
    localStorage.setItem("ndTexWrap", on ? "1" : "0");
    if (!on) requestAnimationFrame(() => { paint(); syncGeometry(); });
  };
  const statusEl = wrap.querySelector(".tex-chip");
  const pv = wrap.querySelector(".split-preview");
  ta.value = text;

  const problems = problemsPanel((d) => {
    if (!d.line) return;
    if (!d.path || d.path === currentPath) gotoLine(d.line);
    else ctx.openFile?.(d.path, d.line);
  });
  wrap.querySelector(".split-edit").appendChild(problems.el);

  // --- highlighting overlay
  const hlLines = hl.querySelector(".tex-hl-lines");
  const hlr = createHighlighter(hlLines);
  // Stretch the overlay's lines by the tiny factor that makes their total height
  // equal the textarea's (both have a uniform pitch, so every line then lines up).
  const fitHeight = () => {
    const c = getComputedStyle(ta);
    const taContent = ta.scrollHeight - parseFloat(c.paddingTop) - parseFloat(c.paddingBottom);
    const hlContent = hlLines.offsetHeight - (hlLines.lastElementChild?.offsetHeight || 0);
    const k = hlContent > 0 ? taContent / hlContent : 1;
    hlLines.style.transform = Math.abs(k - 1) < 0.02 ? `scaleY(${k})` : "";
  };
  let hlQueued = false;
  const paint = () => {
    hlQueued = false;
    hlr.update(ta.value);
    fitHeight();
    hl.scrollTop = ta.scrollTop;
    hl.scrollLeft = ta.scrollLeft;
  };
  const queuePaint = () => {
    if (hlQueued || editArea.classList.contains("wrap")) return;
    hlQueued = true;
    requestAnimationFrame(paint);
  };
  ta.addEventListener("scroll", () => { hl.scrollTop = ta.scrollTop; hl.scrollLeft = ta.scrollLeft; }, { passive: true });
  // The coloured overlay must lay lines out exactly like the textarea. WebKit
  // snaps textarea lines to whole device pixels (at 0.9 zoom a 25.2px line is
  // drawn 24.44px tall) and wraps them by its own rules, which an ordinary
  // element can't reproduce. So: no soft wrap while highlighting (lines scroll
  // sideways; character advances match exactly), the line pitch is measured
  // with a hidden probe textarea, and `fitHeight` removes sub-pixel drift.
  // "Wrap" switches to the plain, wrapping textarea without colours.
  const probe = h(`<textarea class="editor tex-input tex-probe" tabindex="-1" aria-hidden="true"></textarea>`);
  editArea.appendChild(probe);
  let geomKey = "";
  const calibrate = () => {
    probe.value = "a\n".repeat(99) + "a";
    const h100 = probe.scrollHeight;
    probe.value = "a\n".repeat(999) + "a";
    const pitch = (probe.scrollHeight - h100) / 900;
    probe.value = "";
    if (!(pitch > 0)) return;
    hl.style.lineHeight = `${pitch}px`;
    hl.style.setProperty("--tex-lh", `${pitch}px`);
  };
  const syncGeometry = () => {
    if (!ta.isConnected) return;
    const cs = getComputedStyle(ta);
    const key = `${devicePixelRatio}|${cs.fontSize}|${cs.lineHeight}|${cs.fontFamily}`;
    if (key !== geomKey) {
      geomKey = key;
      calibrate();
    }
    // Same viewport as the textarea's client area, so both scroll the same distance.
    hl.style.right = `${ta.offsetWidth - ta.clientWidth}px`;
    hl.style.bottom = `${ta.offsetHeight - ta.clientHeight}px`;
    fitHeight();
    hl.scrollTop = ta.scrollTop;
    hl.scrollLeft = ta.scrollLeft;
  };
  const ro = new ResizeObserver(syncGeometry);
  ro.observe(ta);
  window.addEventListener("resize", syncGeometry);
  // A custom theme can change the mono font, and with it the line pitch.
  window.addEventListener("nd-theme", syncGeometry);

  function gotoLine(line) {
    const off = lineStartOffset(ta.value, line);
    const end = ta.value.indexOf("\n", off);
    ta.focus({ preventScroll: true });
    ta.setSelectionRange(off, end === -1 ? ta.value.length : end);
    const lh = parseFloat(getComputedStyle(ta).lineHeight) || 22;
    // Measure the real offset of the line through the overlay (handles soft wrap).
    const lnEl = editArea.classList.contains("wrap") ? null : hlr.lineEl(line);
    const top = lnEl ? lnEl.offsetTop : (line - 1) * lh;
    ta.scrollTop = Math.max(0, top - ta.clientHeight * 0.35);
  }

  // --- compile
  async function compile(full) {
    clearTimeout(timer);
    const my = ++seq;
    const content = ta.value;
    chip(statusEl, "busy", (await firstRunPending()) ? FIRST_RUN_TEXT : full ? "Compiling…" : "Updating…");
    let r;
    try {
      r = await invoke("latex_compile", { root: ctx.root, path: currentPath, content, full });
    } catch (e) {
      if (destroyed || my !== seq) return;
      chip(statusEl, "fail", "Can't compile");
      problems.show([{ severity: "error", message: String(e), file: "", line: null, path: null }], "");
      if (!hasPdf) pdf?.setPlaceholder(String(e));
      return;
    }
    if (r.engine === "tectonic") firstRun = Promise.resolve(false);
    if (destroyed || my !== seq || r.cancelled || !pdf) return;
    state = { job: r.job, main: r.main, redirected: r.redirected };
    const settled = r.ok && !r.diagnostics.some((d) => /undefined|Rerun/.test(d.message));
    last = { content, full, settled };
    if (r.notice) ctx.setStatus?.(r.notice);
    problems.show(r.diagnostics, r.log);
    errorLines = new Set(r.diagnostics.filter((d) => d.severity === "error" && d.line && (!d.path || d.path === currentPath)).map((d) => d.line));
    hlr.setErrors(errorLines);
    if (r.has_pdf && (r.ok || !hasPdf)) {
      try {
        await loadPdf(pdf, r.job);
        hasPdf = true;
        exportBtn.disabled = false;
      } catch (e) { if (!hasPdf) pdf.setPlaceholder(String(e)); }
    } else if (!r.has_pdf && !hasPdf) {
      pdf.setPlaceholder("No PDF yet — fix the problems on the left.");
    }
    if (destroyed || my !== seq) return;
    const secs = `${(r.ms / 1000).toFixed(1)}s`;
    const where = r.redirected ? ` · ${r.main.split("/").pop()}` : "";
    chip(statusEl, r.ok ? "ok" : "fail", `${r.engine}${where} · ${secs}`);
    statusEl.title = r.redirected ? `Compiled the root file ${r.main} (saved version). Changes here are compiled when you save.` : "";
  }

  // --- input handling
  ta.addEventListener("input", () => {
    ctx.onDirty(ta.value !== original);
    queuePaint();
    clearTimeout(timer);
    // A chapter compiled through its root only changes the PDF once saved.
    if (!state.redirected) timer = setTimeout(() => compile(false), QUICK_DELAY);
  });
  ta.addEventListener("keydown", (e) => {
    const mod = e.ctrlKey || e.metaKey;
    if (mod && e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      compile(true);
      return;
    }
    if (mod && !e.shiftKey && e.key.toLowerCase() === "j") {
      e.preventDefault();
      syncToPdf();
      return;
    }
    if (mod && !e.shiftKey && !e.altKey) {
      const t = LATEX_TOOLS.find((t) => t.key && t.key === e.key.toLowerCase());
      if (t) { e.preventDefault(); e.stopPropagation(); applyTex(ta, t); }
      return;
    }
    const handled = handleEditKeys(e, ta);
    if (handled) {
      e.preventDefault();
      if (handled !== "move") ta.dispatchEvent(new Event("input"));
    }
  });
  ta.addEventListener("click", (e) => {
    if (e.ctrlKey || e.metaKey) syncToPdf();
  });

  function syncToPdf() {
    if (!state.job) return;
    const line = lineOf(ta.value, ta.selectionStart);
    forwardSearch(ctx, pdf, state.job, currentPath, line);
  }

  wrap.querySelectorAll("[data-t]").forEach((b) => b.addEventListener("click", () => applyTex(ta, LATEX_TOOLS[+b.dataset.t])));
  wrap.querySelector("[data-a=compile]").onclick = () => compile(true);
  wrapBtn.onclick = () => setWrap(!editArea.classList.contains("wrap"));
  wrap.querySelector("[data-a=sync]").onclick = syncToPdf;

  dragGutter(wrap);
  ctx.el.appendChild(wrap);
  ({ pdf, exportBtn } = await makePdfPane(ctx, pv, () => state));
  wireInverseSearch(ctx, pdf, () => state.job, (loc) => {
    if (loc.path === currentPath) gotoLine(loc.line);
    else ctx.openFile?.(loc.path, loc.line);
  });
  paint();
  setWrap(localStorage.getItem("ndTexWrap") === "1");
  compile(true);
  setTimeout(() => ta.focus(), 0);

  const taFinder = createTextareaFinder(ta, ctx.onFindCount);

  return {
    canEdit: true,
    setPath(p) { currentPath = p; },
    gotoLine,
    find: (q, o) => taFinder.find(q, o),
    clearFind: () => taFinder.clear(),
    async save() {
      const content = ta.value;
      await invoke("write_text", { root: ctx.root, path: currentPath, content });
      original = content;
      ctx.onDirty(ta.value !== original);
      // Skip the full compile when the quick one already settled this exact text.
      if (!(last && last.content === content && (last.full || last.settled)) || state.redirected) compile(true);
    },
    destroy() {
      destroyed = true;
      ro.disconnect();
      window.removeEventListener("resize", syncGeometry);
      window.removeEventListener("nd-theme", syncGeometry);
      clearTimeout(timer);
      if (state.job) invoke("latex_cancel", { job: state.job }).catch(() => {});
      pdf?.destroy();
    },
  };
}
