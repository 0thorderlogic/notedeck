// File viewers and editors. Each `open*` renders into `ctx.el` and returns a
// controller: { canEdit, save?(), destroy?() }.
//
// ctx = { root, path, kind, el, theme, edit (bool), onDirty(bool), setStatus(text) }

import { invoke, fileUrl, dirUrl, esc, h, debounce, extOf, icon, toast, confirmBox } from "./util.js";

const SANDBOX = "allow-scripts allow-popups allow-forms allow-modals allow-downloads";

export const EDITABLE = new Set(["markdown", "html", "text", "sheet"]);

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

// ------------------------------------------------------------------ HTML

function htmlView(ctx) {
  ctx.el.appendChild(frame(fileUrl(ctx.root, ctx.path) + `?t=${Date.now()}`));
  return { canEdit: true };
}

function withBase(html, base) {
  const tag = `<base href="${esc(base)}">`;
  if (/<head[^>]*>/i.test(html)) return html.replace(/<head[^>]*>/i, (m) => m + tag);
  return tag + html;
}

async function htmlEditor(ctx) {
  const text = await invoke("read_text", { root: ctx.root, path: ctx.path });
  const base = dirUrl(ctx.root, ctx.path);
  return splitEditor(ctx, text, {
    preview: (src) => withBase(src, base),
    toolbar: [],
  });
}

// ------------------------------------------------------------------ Markdown

function markdownView(ctx) {
  ctx.el.appendChild(frame(fileUrl(ctx.root, ctx.path, `render=md&theme=${ctx.theme}&t=${Date.now()}`)));
  return { canEdit: true };
}

let mdCss = null;
async function markdownEditor(ctx) {
  const [text, css] = await Promise.all([
    invoke("read_text", { root: ctx.root, path: ctx.path }),
    mdCss ?? invoke("markdown_css"),
  ]);
  mdCss = css;
  const base = dirUrl(ctx.root, ctx.path);
  return splitEditor(ctx, text, {
    preview: async (src) => {
      const body = await invoke("render_markdown", { text: src });
      return `<!DOCTYPE html><html data-theme="${ctx.theme}"><head><meta charset="utf-8"><base href="${esc(base)}"><style>${mdCss}</style></head><body>${body}</body></html>`;
    },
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
  { icon: "link", title: "Link (Ctrl+K in editor)", wrap: ["[", "](https://)", "link text"] },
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

/** Source editor on the left, live preview on the right. */
function splitEditor(ctx, text, { preview, toolbar }) {
  const wrap = h(`<div class="split">
    <div class="split-edit">
      ${toolbar.length ? `<div class="edit-tools">${toolbar.map((t, i) => `<button class="icon-btn" data-t="${i}" title="${esc(t.title)}">${icon(t.icon)}</button>`).join("")}</div>` : ""}
      <textarea class="editor" spellcheck="false"></textarea>
    </div>
    <div class="split-gutter"></div>
    <div class="split-preview"></div>
  </div>`);
  const ta = wrap.querySelector("textarea");
  const pv = wrap.querySelector(".split-preview");
  ta.value = text;
  let original = text;
  let pf = null;

  const refresh = debounce(async () => {
    const doc = await preview(ta.value);
    // Keep preview scroll position across refreshes.
    let y = 0;
    try { y = pf?.contentWindow?.scrollY ?? 0; } catch { /* sandboxed */ }
    const nf = frame(null, { srcdoc: doc });
    nf.addEventListener("load", () => { try { nf.contentWindow.scrollTo(0, y); } catch { /* ignore */ } }, { once: true });
    pv.replaceChildren(nf);
    pf = nf;
  }, 250);

  ta.addEventListener("input", () => { ctx.onDirty(ta.value !== original); refresh(); });
  ta.addEventListener("keydown", (e) => {
    if (e.key === "Tab") {
      e.preventDefault();
      ta.setRangeText("  ", ta.selectionStart, ta.selectionEnd, "end");
      ta.dispatchEvent(new Event("input"));
    } else if ((e.ctrlKey || e.metaKey) && !e.shiftKey) {
      const t = toolbar.find((t) => t.key === e.key.toLowerCase());
      if (t) { e.preventDefault(); applyTool(ta, t); }
    }
  });
  wrap.querySelectorAll("[data-t]").forEach((b) => b.addEventListener("click", () => applyTool(ta, toolbar[+b.dataset.t])));
  dragGutter(wrap);
  ctx.el.appendChild(wrap);
  refresh();
  setTimeout(() => ta.focus(), 0);
  return {
    canEdit: true,
    async save() {
      await invoke("write_text", { root: ctx.root, path: ctx.path, content: ta.value });
      original = ta.value;
      ctx.onDirty(false);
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

// ------------------------------------------------------------------ Text

async function textView(ctx) {
  const text = await invoke("read_text", { root: ctx.root, path: ctx.path });
  if (!ctx.edit) {
    const pre = h(`<pre class="text-view"></pre>`);
    pre.textContent = text;
    ctx.el.appendChild(pre);
    return { canEdit: true };
  }
  const ta = h(`<textarea class="editor full" spellcheck="false"></textarea>`);
  ta.value = text;
  let original = text;
  ta.addEventListener("input", () => ctx.onDirty(ta.value !== original));
  ta.addEventListener("keydown", (e) => {
    if (e.key === "Tab") { e.preventDefault(); ta.setRangeText("  ", ta.selectionStart, ta.selectionEnd, "end"); ta.dispatchEvent(new Event("input")); }
  });
  ctx.el.appendChild(ta);
  setTimeout(() => ta.focus(), 0);
  return {
    canEdit: true,
    async save() {
      await invoke("write_text", { root: ctx.root, path: ctx.path, content: ta.value });
      original = ta.value;
      ctx.onDirty(false);
    },
  };
}

// ------------------------------------------------------------------ Image

function imageView(ctx) {
  const wrap = h(`<div class="image-view fit"><img alt=""></div>`);
  const img = wrap.querySelector("img");
  img.src = fileUrl(ctx.root, ctx.path) + `?t=${Date.now()}`;
  img.addEventListener("click", () => wrap.classList.toggle("fit"));
  img.addEventListener("load", () => ctx.setStatus(`${img.naturalWidth} × ${img.naturalHeight}px — click to toggle actual size`));
  ctx.el.appendChild(wrap);
  return { canEdit: false };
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
    wrap.querySelector(".find-count").textContent = matchesCount.total ? `${matchesCount.current}/${matchesCount.total}` : "";
  });
  pageInput.addEventListener("change", () => { pdfViewer.currentPageNumber = Math.min(doc.numPages, Math.max(1, +pageInput.value || 1)); });
  zoomSel.addEventListener("change", () => { pdfViewer.currentScaleValue = zoomSel.value; });
  wrap.querySelector("[data-a=prev]").onclick = () => pdfViewer.previousPage();
  wrap.querySelector("[data-a=next]").onclick = () => pdfViewer.nextPage();
  wrap.querySelector("[data-a=in]").onclick = () => pdfViewer.increaseScale();
  wrap.querySelector("[data-a=out]").onclick = () => pdfViewer.decreaseScale();
  const find = wrap.querySelector(".find");
  const doFind = (again = false, prev = false) =>
    eventBus.dispatch("find", { source: null, type: again ? "again" : "", query: find.value, caseSensitive: false, entireWord: false, highlightAll: true, findPrevious: prev, matchDiacritics: false });
  find.addEventListener("input", debounce(() => doFind(), 200));
  find.addEventListener("keydown", (e) => { if (e.key === "Enter") doFind(true, e.shiftKey); });
  ctx.setStatus(`${doc.numPages} page${doc.numPages === 1 ? "" : "s"}`);

  return {
    canEdit: false,
    find: () => find.focus(),
    destroy() { pdfViewer.cleanup?.(); doc.destroy(); },
  };
}

// ------------------------------------------------------------------ DOCX (docx-preview)

async function docxView(ctx) {
  const data = await readBytes(ctx);
  const wrap = h(`<div class="doc-wrap">
    <div class="sub-toolbar"><span class="note-badge">Preview</span><span class="muted">Word documents are read-only here — use “Open externally” to edit.</span></div>
    <div class="docx-scroll"><div class="docx-host"></div></div>
  </div>`);
  ctx.el.appendChild(wrap);
  await window.docx.renderAsync(data, wrap.querySelector(".docx-host"), null, {
    className: "docx", inWrapper: true, breakPages: true, ignoreLastRenderedPageBreak: true,
    experimental: true, renderHeaders: true, renderFooters: true, renderFootnotes: true, useBase64URL: true,
  });
  return { canEdit: false };
}

// ------------------------------------------------------------------ Spreadsheets (SheetJS)

const MAX_ROWS = 2000, MAX_COLS = 200;
let warnedFormatting = false;

async function sheetView(ctx) {
  const XLSX = window.XLSX;
  const ext = extOf(ctx.path);
  const isText = ext === "csv" || ext === "tsv";
  let wb;
  if (isText) {
    const text = await invoke("read_text", { root: ctx.root, path: ctx.path });
    wb = XLSX.read(text, { type: "string", FS: ext === "tsv" ? "\t" : undefined, raw: false });
  } else {
    wb = XLSX.read(await readBytes(ctx), { type: "array", cellDates: true, cellStyles: false, sheetStubs: true });
  }
  // Formulas without a cached result are read as empty "stub" cells, which the
  // writer would drop. Keep them as formula cells so saving preserves them.
  for (const ws of Object.values(wb.Sheets)) {
    for (const k in ws) if (k[0] !== "!" && ws[k].t === "z" && ws[k].f) { ws[k].t = "s"; ws[k].v = ""; }
  }
  const wrap = h(`<div class="sheet-wrap">
    <div class="sub-toolbar">${ctx.edit ? `<span class="note-badge edit">Editing</span><span class="muted">Click a cell to change it. Ctrl+S saves.</span>` : `<span class="muted">${wb.SheetNames.length} sheet${wb.SheetNames.length > 1 ? "s" : ""}</span>`}</div>
    <div class="sheet-scroll"></div>
    <div class="sheet-tabs"></div>
  </div>`);
  ctx.el.appendChild(wrap);
  const scroll = wrap.querySelector(".sheet-scroll");
  const tabs = wrap.querySelector(".sheet-tabs");
  let active = 0;

  const draw = () => {
    const ws = wb.Sheets[wb.SheetNames[active]];
    const ref = ws["!ref"] ? XLSX.utils.decode_range(ws["!ref"]) : { s: { r: 0, c: 0 }, e: { r: 0, c: 0 } };
    const rows = Math.min(ref.e.r, MAX_ROWS - 1), cols = Math.min(Math.max(ref.e.c, ctx.edit ? 8 : 0), MAX_COLS - 1);
    const extra = ctx.edit ? 20 : 0;
    let html = `<table class="grid"><thead><tr><th class="corner"></th>`;
    for (let c = 0; c <= cols; c++) html += `<th>${XLSX.utils.encode_col(c)}</th>`;
    html += `</tr></thead><tbody>`;
    for (let r = 0; r <= rows + extra; r++) {
      html += `<tr><th>${r + 1}</th>`;
      for (let c = 0; c <= cols; c++) {
        const addr = XLSX.utils.encode_cell({ r, c });
        const cell = ws[addr];
        let txt = cell ? (cell.w ?? (cell.v instanceof Date ? cell.v.toLocaleDateString() : String(cell.v ?? ""))) : "";
        // Formula without a stored result (file never recalculated): show the formula.
        const formulaOnly = cell && cell.f && txt === "";
        if (formulaOnly) txt = "=" + cell.f;
        const num = (cell && cell.t === "n" ? " num" : "") + (formulaOnly ? " formula" : "");
        html += `<td class="${num}" data-a="${addr}"${ctx.edit ? ' contenteditable="plaintext-only"' : ""}>${esc(txt)}</td>`;
      }
      html += `</tr>`;
    }
    html += `</tbody></table>`;
    if (ref.e.r >= MAX_ROWS || ref.e.c >= MAX_COLS) html += `<p class="muted pad">Showing the first ${MAX_ROWS} rows and ${MAX_COLS} columns.</p>`;
    scroll.innerHTML = html;
    tabs.innerHTML = wb.SheetNames.map((n, i) => `<button class="${i === active ? "active" : ""}" data-i="${i}">${esc(n)}</button>`).join("");
    tabs.querySelectorAll("button").forEach((b) => (b.onclick = () => { active = +b.dataset.i; draw(); }));
  };
  draw();

  if (ctx.edit) {
    scroll.addEventListener("focusout", (e) => {
      const td = e.target.closest("td[data-a]");
      if (!td) return;
      const ws = wb.Sheets[wb.SheetNames[active]];
      const addr = td.dataset.a;
      const val = td.textContent;
      const old = ws[addr] ? (ws[addr].w ?? String(ws[addr].v ?? "")) : "";
      if (val === old) return;
      const num = val.trim() !== "" && !isNaN(Number(val)) ? Number(val) : null;
      if (val === "") delete ws[addr];
      else XLSX.utils.sheet_add_aoa(ws, [[num ?? val]], { origin: addr });
      if (ws[addr]) delete ws[addr].w;
      ctx.onDirty(true);
    });
    scroll.addEventListener("keydown", (e) => {
      const td = e.target.closest("td[data-a]");
      if (!td) return;
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        const { r, c } = XLSX.utils.decode_cell(td.dataset.a);
        const next = e.key === "Enter" ? { r: r + (e.shiftKey ? -1 : 1), c } : { r, c: c + (e.shiftKey ? -1 : 1) };
        scroll.querySelector(`td[data-a="${XLSX.utils.encode_cell(next)}"]`)?.focus();
      } else if (e.key === "Escape") td.blur();
    });
  }

  return {
    canEdit: true,
    async save() {
      document.activeElement?.blur?.();
      if (!isText && !warnedFormatting) {
        const ok = await confirmBox("Save spreadsheet?", "NoteDeck saves cell values. Charts, images and some formatting in this file may be lost. Keep a copy if the formatting matters.", "Save");
        if (!ok) return false;
        warnedFormatting = true;
      }
      if (isText) {
        const ws = wb.Sheets[wb.SheetNames[0]];
        const out = XLSX.utils.sheet_to_csv(ws, { FS: ext === "tsv" ? "\t" : ",", blankrows: false });
        await invoke("write_text", { root: ctx.root, path: ctx.path, content: out });
      } else {
        const bookType = { xls: "biff8", xlsm: "xlsm", ods: "ods" }[ext] || "xlsx";
        const out = XLSX.write(wb, { bookType, type: "array", compression: true });
        await invoke("write_bytes", new Uint8Array(out), { headers: { root: String(ctx.root), path: encodeURIComponent(ctx.path) } });
      }
      ctx.onDirty(false);
      return true;
    },
  };
}

// ------------------------------------------------------------------ PPTX (pptx-browser)

async function pptxView(ctx) {
  const wrap = h(`<div class="slides-wrap">
    <div class="sub-toolbar"><span class="note-badge">Preview</span><span class="muted slide-info">Loading slides…</span><span class="grow"></span>
      <button class="btn small" data-a="hifi" title="Render with LibreOffice for best fidelity">High-fidelity preview</button></div>
    <div class="slides-scroll"></div>
  </div>`);
  ctx.el.appendChild(wrap);
  const list = wrap.querySelector(".slides-scroll");
  wrap.querySelector("[data-a=hifi]").onclick = () => hifi();
  let renderer = null;
  let observer = null;

  async function hifi() {
    try {
      wrap.querySelector(".slide-info").textContent = "Converting with LibreOffice…";
      const buf = await invoke("convert_to_pdf", { root: ctx.root, path: ctx.path });
      cleanup();
      ctx.el.replaceChildren();
      Object.assign(ctrl, await pdfView(ctx, new Uint8Array(buf), "LibreOffice preview"));
    } catch (e) {
      toast(String(e), "error");
      wrap.querySelector(".slide-info").textContent = "";
    }
  }
  function cleanup() { observer?.disconnect(); renderer?.destroy?.(); }

  const ctrl = { canEdit: false, destroy: () => cleanup() };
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
  const box = h(`<div class="empty-state"><div class="spinner"></div><p>Preparing preview with LibreOffice…</p></div>`);
  ctx.el.appendChild(box);
  try {
    const buf = await invoke("convert_to_pdf", { root: ctx.root, path: ctx.path });
    box.remove();
    return await pdfView(ctx, new Uint8Array(buf), "LibreOffice preview");
  } catch (e) {
    box.remove();
    return otherView(ctx, String(e));
  }
}

// ------------------------------------------------------------------ Anything else

function otherView(ctx, message = "") {
  const el = h(`<div class="empty-state">
    <div class="big-icon">${icon("file")}</div>
    <h2>${esc(ctx.path.split("/").pop())}</h2>
    <p class="muted">${esc(message || "NoteDeck can't preview this file type.")}</p>
    <button class="btn primary">${icon("external")} Open with default app</button>
  </div>`);
  el.querySelector("button").onclick = () => invoke("open_external", { root: ctx.root, path: ctx.path }).catch((e) => toast(String(e), "error"));
  ctx.el.appendChild(el);
  return { canEdit: false };
}
