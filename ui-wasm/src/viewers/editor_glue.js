// CodeMirror 6 glue for the Rust viewers (editor_bridge.rs).
// Wraps `window.NoteDeckEditor` loaded from `vendor/editor-bundle.js`.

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
