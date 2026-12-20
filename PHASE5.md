# Phase 5: Leptos (Rust/WASM) UI

Working notes for moving `ui/*.js` to a Leptos CSR app built by Trunk. Branch: `phase5-leptos`.

## Ground rules

- **Cutover done (stage 5).** The Leptos UI is the default (`frontendDist: "../ui-wasm/dist"`,
  Trunk runs from `beforeDevCommand` / `beforeBuildCommand`); the old JS UI and
  `tauri.leptos.conf.json` are gone (see git history before the cutover commit).
- **`src-tauri` stays its own crate root** (no workspace root): `target/`, `Cargo.lock`, the
  release profile, installer paths, CI globs and the commands in `CLAUDE.md` do not move.
  Plain `cargo run` / `cargo check` / `cargo test` in `src-tauri/` never need Trunk.
- **Kept as they are:** `ui/app.css`, `ui/vendor/pdfjs/`, `ui/vendor/katex/`, `ui/frame-bridge.js`,
  `ui/icon.png`. Trunk copies them into `ui-wasm/dist/` at the same unhashed paths, because
  `protocol.rs` embeds `ui/frame-bridge.js` with `include_str!` and resolves
  `vendor/katex/<file>` from the embedded assets.
- **Security properties unchanged:** `NOTE_CSP` and its tests, sandboxed preview frames
  (`allow-scripts`, no `allow-same-origin`), the `{nd: true, token}` postMessage protocol with
  token + `e.source` checks, link interception in Word/PowerPoint views. The Leptos config only
  adds `'wasm-unsafe-eval'` to the app CSP's `script-src`.
- **Offline only.** No CDNs, no web fonts.
- 100% behaviour parity per module (checklists below); verify in the real app via the dev hook.

## Layout

```
crates/notedeck-types/   serde-only structs shared by src-tauri and ui-wasm (same JSON as today)
ui-wasm/                 Leptos 0.8 CSR app (own Cargo root, own Cargo.lock/target)
  Trunk.toml             dist = "dist"
  index.html             Trunk entry: copies ../ui assets, builds the crate
  src/
    main.rs              mount
    tauri.rs             invoke / listen wrappers (window.__TAURI__ via js-sys + serde-wasm-bindgen)
    util.rs              port of ui/util.js (urls, esc, icons, toast, modal, context menu)
    state.rs             app state (port of app.js `S`) as signals, provided by context
    app.rs               shell layout
    sidebar.rs tabs.rs toolbar.rs search.rs notes.rs settings.rs find.rs outline.rs
    viewers/             one module per viewer kind (port of ui/viewers.js, ui/latex.js)
    debug.rs             debug-only window.__nd equivalent for probes
```

Types: `notedeck-types` derives `Serialize + Deserialize`. Fields that are `&'static str` in the
backend today (`kind`, `source`, …) become `String` there; the JSON is identical.

## Stages

1. **Walking skeleton.** Toolchain (`wasm32-unknown-unknown`, Trunk 0.22.2, Leptos 0.8.23),
   `ui-wasm` crate, Trunk asset copying, `tauri.leptos.conf.json`, `tauri.rs`, `state.rs`
   contracts, shell with the library tree and one trivial viewer (image + plain text).
   Proven in a **release** `cargo tauri build --config tauri.leptos.conf.json`, not just dev
   (CSP, asset paths, KaTeX route, frame bridge).
2. **Shared types.** `crates/notedeck-types`; src-tauri switches its IPC structs to it.
3. **Shell parity** (`app.js`): sidebar (favorites, recent, tags, trees with targeted updates,
   drag/drop move, context menus, keyboard nav, resizer, collapse), tabs, history, toolbar
   (breadcrumb, tags, favorite, notes, outline, edit/save), status bar, search palette, find bar,
   outline popover, companion-notes drawer, settings modal + themes, folder view (sort/filter),
   home/overview, drag-drop import overlay, keyboard shortcuts, autosave, persisted tabs.
4. **Viewers** (`viewers.js`), one agent per group, disjoint files:
   a. markdown view/editor, html editor, split editor, text/code view/editor, image, other;
   b. pdf (pdf.js interop), office (LibreOffice), docx, pptx;
   c. spreadsheet (virtualized grid, editing, find);
   d. LaTeX editor/view (`latex.js`: overlay highlighter, compile, SyncTeX, log panel).
5. **Cutover.** Make `ui-wasm/dist` the default `frontendDist` with `beforeDevCommand` /
   `beforeBuildCommand` running Trunk, delete the ported JS, update CI (`wasm32-unknown-unknown`,
   Trunk), README and `CLAUDE.md`. `cargo tauri build` must succeed on a clean checkout.

## Status

- [x] Stage 1 (walking skeleton; release build verified under the app CSP)
- [x] Stage 2 (shared types: every IPC struct lives in `notedeck-types`, used by `src-tauri` and `ui-wasm`; wire JSON verified unchanged in both UIs)
- [x] Stage 3 (shell)
- [x] Stage 4a text viewers  - [x] 4b pdf + LaTeX, docx/pptx/office  - [x] 4c sheets  - [x] 4d LaTeX
- Integration: all viewers render, find/word count/outline reach the shell, rapid switching is
  panic-free (dev-hook probe). Tidy-up left: `text_util`, `latex_hl`, `latex_keys`, `latex_ui`
  are `#[path]` modules (declare them in `viewers/mod.rs`); viewers report some errors through
  the status bar or their own toast instead of `util::toast`.
- [x] Stage 5 (cutover: Leptos is the default; `ui/app.js`, `viewers.js`, `latex.js`, `util.js`, `index.html` and
  `tauri.leptos.conf.json` removed; `ui/` keeps only the shared assets (`app.css`, `frame-bridge.js`, `icon.png`,
  `vendor/`); CI installs the wasm target and Trunk 0.22.2; README and CLAUDE.md updated; the `#[path]` viewer
  modules are declared in `viewers/mod.rs`. `build.rs` creates an empty `ui-wasm/dist` so `cargo check`/`test` work
  on a fresh checkout. Doc comments in `ui-wasm` that say "port of `ui/app.js`" etc. refer to the removed JS.)
