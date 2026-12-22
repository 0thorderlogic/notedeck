// CodeMirror 6 glue for the Rust viewers (editor_bridge.rs).
// Wraps `window.NoteDeckEditor` from `vendor/editor-bundle.js`, which is loaded on the first
// editor open so the Home screen doesn't pay for it.

const pending = new Map(); // url -> Promise

function once(url, make) {
  let p = pending.get(url);
  if (!p) {
    p = new Promise((resolve, reject) => {
      const el = make();
      el.onload = () => resolve();
      el.onerror = () => {
        el.remove();
        pending.delete(url); // let the next open try again
        reject(new Error(`Cannot load ${url}`));
      };
    });
    pending.set(url, p);
  }
  return p;
}

/** Vendor sheets go before app.css, which overrides some of their rules. */
export function loadCss(url) {
  return once(url, () => {
    const el = document.createElement("link");
    el.rel = "stylesheet";
    el.href = url;
    document.head.insertBefore(el, document.head.querySelector('link[href="app.css"]'));
    return el;
  });
}

export function loadScript(url) {
  return once(url, () => {
    const el = document.createElement("script");
    el.src = url;
    document.head.appendChild(el);
    return el;
  });
}

/**
 * Resolves once `window.NoteDeckEditor` can be used. `math` also loads KaTeX, which the Markdown
 * live preview renders formulas with (it shows their source when KaTeX is missing).
 */
export async function ensureEditorLoaded(math) {
  const katex = math
    ? Promise.all([loadCss("vendor/katex/katex.inline.css"), loadScript("vendor/katex/katex.min.js")])
        .catch((e) => console.warn(e))
    : null;
  await Promise.all([loadCss("vendor/editor-bundle.css"), loadScript("vendor/editor-bundle.js"), katex]);
}

export class EditorCore {
  constructor(container, opts) {
    if (!window.NoteDeckEditor || typeof window.NoteDeckEditor.create !== "function") {
      throw new Error("NoteDeckEditor bundle is not loaded");
    }
    this.handle = window.NoteDeckEditor.create(container, opts || {});
  }

  getValue() {
    return this.handle ? this.handle.getValue() : "";
  }

  setValue(v, preserveCursor = true) {
    this.handle?.setValue(String(v ?? ""), !!preserveCursor);
  }

  setMode(mode) {
    this.handle?.setMode(mode);
  }

  setWrap(wrap) {
    this.handle?.setWrap(!!wrap);
  }

  setTheme(theme) {
    this.handle?.setTheme(theme);
  }

  focus() {
    this.handle?.focus();
  }

  revealLine(line) {
    this.handle?.revealLine(line);
  }

  getCursorLine() {
    return this.handle ? this.handle.getCursorLine() : 1;
  }

  getSelectionText() {
    return this.handle ? String(this.handle.getSelection()?.text ?? "") : "";
  }

  replaceSelection(text) {
    this.handle?.replaceSelection(String(text ?? ""));
  }

  getTopLine() {
    return this.handle ? this.handle.getTopLine() : 1;
  }

  scrollToLine(line) {
    this.handle?.scrollToLine(line);
  }

  setCursorLine(line) {
    this.handle?.setCursorLine(line);
  }

  format(name) {
    this.handle?.format(name);
  }

  setBaseUrl(url) {
    this.handle?.setBaseUrl(url);
  }

  openSearch() {
    this.handle?.openSearch();
  }

  setDiagnostics(items) {
    this.handle?.setDiagnostics(Array.isArray(items) ? items : []);
  }

  destroy() {
    this.handle?.destroy();
    this.handle = null;
  }
}
