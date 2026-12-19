// pdf.js glue for the Rust PDF viewer (pdf.rs). Port of viewers.js `loadPdfJs` and the
// document handling inside `pdfView`: the toolbar lives in Rust, everything that talks to
// pdf.js classes (EventBus, PDFViewer, PDFFindController, ...) lives here.
//
// The app CSP forbids eval, so pdf.js is loaded as plain ES modules from vendor/pdfjs/.

let mods = null;

function assetBase() {
  return new URL("vendor/pdfjs/", document.baseURI).href;
}

export function loadPdfJs() {
  if (!mods) {
    mods = (async () => {
      const base = assetBase();
      const lib = await import(base + "pdf.min.mjs");
      lib.GlobalWorkerOptions.workerSrc = base + "pdf.worker.min.mjs";
      globalThis.pdfjsLib = lib; // required by pdf_viewer.mjs
      const viewer = await import(base + "pdf_viewer.mjs");
      return { lib, viewer };
    })();
    mods.catch(() => { mods = null; });
  }
  return mods;
}

const mk = (html) => {
  const t = document.createElement("template");
  t.innerHTML = html.trim();
  return t.content.firstElementChild;
};

// FindState.PENDING in pdf.js
const FIND_PENDING = 3;

/**
 * One viewer inside `area` (a position:relative element). `cb` holds Rust callbacks:
 *   onDoc(numPages), onPage(n), onScale(presetValue, scale), onFind(current, total)
 * `reload(bytes)` renders the new document behind the current one and swaps when it is
 * drawn, keeping zoom and scroll position (used by the LaTeX preview).
 */
export class PdfCore {
  constructor(area, cb) {
    this.area = area;
    this.cb = cb;
    this.cur = null; // { container, eventBus, linkService, findController, pdfViewer, doc }
    this.reloadSeq = 0;
    this.destroyed = false;
  }

  makeBundle(V) {
    const container = mk(`<div class="pdf-container"><div class="pdfViewer"></div></div>`);
    this.area.appendChild(container);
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
    eventBus.on("pagechanging", (e) => { if (this.cur === b) this.cb.onPage(e.pageNumber); });
    eventBus.on("scalechanging", (e) => { if (this.cur === b) this.cb.onScale(e.presetValue || "", e.scale); });
    eventBus.on("updatefindmatchescount", ({ matchesCount }) => {
      if (this.cur !== b) return;
      this.cb.onFind(matchesCount.current || 0, matchesCount.total || 0);
    });
    return b;
  }

  async openDoc(lib, b, bytes) {
    const base = assetBase();
    const task = lib.getDocument({ data: bytes, cMapUrl: base + "cmaps/", cMapPacked: true, standardFontDataUrl: base + "standard_fonts/", isEvalSupported: false });
    b.doc = await task.promise;
    b.pdfViewer.setDocument(b.doc);
    b.linkService.setDocument(b.doc, null);
  }

  disposeBundle(b) {
    try { b.pdfViewer.cleanup?.(); } catch { /* ignore */ }
    b.doc?.destroy();
    b.container.remove();
  }

  /** Resolves with the page count, or 0 when a newer reload (or destroy) superseded this one. */
  async reload(bytes) {
    const { lib, viewer: V } = await loadPdfJs();
    if (this.destroyed) return 0;
    const seq = ++this.reloadSeq;
    const b = this.makeBundle(V);
    b.container.style.visibility = "hidden";
    if (this.cur) {
      b.scaleValue = this.cur.pdfViewer.currentScaleValue;
      b.scroll = { top: this.cur.container.scrollTop, left: this.cur.container.scrollLeft };
    }
    const ready = new Promise((r) => { b.ready = r; });
    const drawn = new Promise((r) => b.eventBus.on("pagerendered", r));
    try {
      await this.openDoc(lib, b, bytes);
      await ready;
      await Promise.race([drawn, new Promise((r) => setTimeout(r, 600))]);
    } catch (e) {
      this.disposeBundle(b);
      throw e;
    }
    if (this.destroyed || seq !== this.reloadSeq) { this.disposeBundle(b); return 0; }
    const old = this.cur;
    this.cur = b;
    b.container.style.visibility = "";
    this.cb.onDoc(b.doc.numPages);
    this.cb.onPage(b.pdfViewer.currentPageNumber || 1);
    if (old) this.disposeBundle(old);
    return b.doc.numPages;
  }

  numPages() { return this.cur ? this.cur.doc.numPages : 0; }
  setPage(n) { if (this.cur) this.cur.pdfViewer.currentPageNumber = Math.min(this.cur.doc.numPages, Math.max(1, n | 0 || 1)); }
  prev() { this.cur?.pdfViewer.previousPage(); }
  next() { this.cur?.pdfViewer.nextPage(); }
  zoomIn() { this.cur?.pdfViewer.increaseScale(); }
  zoomOut() { this.cur?.pdfViewer.decreaseScale(); }
  setScale(v) { if (this.cur) this.cur.pdfViewer.currentScaleValue = v; }

  /** pdf.js find; resolves with [current, total] once the counts settle. */
  find(query, again, prev) {
    const b = this.cur;
    const q = String(query || "");
    if (!b) return Promise.resolve([0, 0]);
    const base = { source: null, caseSensitive: false, entireWord: false, findPrevious: false, matchDiacritics: false };
    if (!q) {
      this.cb.onFind(0, 0);
      b.eventBus.dispatch("find", { ...base, type: "", query: "", highlightAll: false });
      return Promise.resolve([0, 0]);
    }
    return new Promise((resolve) => {
      let last = [0, 0];
      let timer = null;
      let started = false;
      let finished = false;
      const settle = () => {
        clearTimeout(timer);
        timer = setTimeout(done, 250);
      };
      const onCount = ({ matchesCount }) => {
        last = [matchesCount.current || 0, matchesCount.total || 0];
        if (started) settle();
      };
      const onState = ({ state, matchesCount }) => {
        if (state === FIND_PENDING) return;
        started = true;
        if (matchesCount) last = [matchesCount.current || 0, matchesCount.total || 0];
        settle();
      };
      const hard = setTimeout(done, 4000);
      function done() {
        if (finished) return;
        finished = true;
        clearTimeout(timer);
        clearTimeout(hard);
        b.eventBus.off("updatefindmatchescount", onCount);
        b.eventBus.off("updatefindcontrolstate", onState);
        resolve(last);
      }
      b.eventBus.on("updatefindmatchescount", onCount);
      b.eventBus.on("updatefindcontrolstate", onState);
      b.eventBus.dispatch("find", { ...base, type: again ? "again" : "", query: q, highlightAll: true, findPrevious: !!prev });
    });
  }

  clearFind() {
    this.cb.onFind(0, 0);
    this.cur?.eventBus.dispatch("find", {
      source: null, type: "", query: "",
      caseSensitive: false, entireWord: false, highlightAll: false, findPrevious: false, matchDiacritics: false,
    });
  }

  /** SyncTeX inverse search: a click -> [page, x, y] (bp from the page's top-left), or null. */
  inverseAt(clientX, clientY, target) {
    const viewer = this.cur?.pdfViewer;
    const pageEl = target?.closest?.(".page[data-page-number]");
    if (!viewer || !pageEl) return null;
    const page = +pageEl.dataset.pageNumber;
    const pv = viewer.getPageView(page - 1);
    if (!pv?.pdfPage) return null;
    const r = pageEl.getBoundingClientRect();
    const [x, y] = pv.viewport.convertToPdfPoint(clientX - r.left - pageEl.clientLeft, clientY - r.top - pageEl.clientTop);
    const pageH = pv.pdfPage.view[3];
    return [page, x, pageH - y];
  }

  /** SyncTeX forward search: scroll to the place (bp from the page's top) and flash a marker. */
  showLocation(page, x, y, width, height) {
    const viewer = this.cur?.pdfViewer;
    if (!viewer) return false;
    const pv = viewer.getPageView(page - 1);
    if (!pv?.pdfPage) return false;
    const pageH = pv.pdfPage.view[3];
    const top = pageH - y; // PDF user space has its origin at the bottom-left
    viewer.scrollPageIntoView({ pageNumber: page, destArray: [null, { name: "XYZ" }, null, Math.min(pageH, top + 60), null], allowNegativeOffset: true });
    const [ax, ay] = pv.viewport.convertToViewportPoint(x, top);
    const [bx, by] = pv.viewport.convertToViewportPoint(x + Math.max(width, 20), top - height);
    const mark = mk(`<div class="synctex-mark"></div>`);
    Object.assign(mark.style, { left: `${Math.min(ax, bx) - 3}px`, top: `${Math.min(ay, by) - 3}px`, width: `${Math.abs(bx - ax) + 6}px`, height: `${Math.abs(by - ay) + 6}px` });
    pv.div.appendChild(mark);
    setTimeout(() => mark.remove(), 1600);
    return true;
  }

  destroy() {
    this.destroyed = true;
    if (this.cur) this.disposeBundle(this.cur);
    this.cur = null;
  }
}
