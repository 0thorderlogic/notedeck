# NoteDeck — native notes library for Linux & Windows

A lightweight desktop app that shows all your notes (HTML, Markdown, PDF, Office docs,
text) in one place, organized as real folders on disk, with tags, favorites and
full-text search.

## 1. Stack decision

| Need | Choice | Why |
|---|---|---|
| Linux + Windows, not GNOME-only | **Tauri 2** | One Rust codebase. Uses the OS web engine (WebKitGTK on Linux, WebView2 on Windows), so no bundled Chromium. Typical RAM use is 60–150 MB, versus 300+ MB for Electron. |
| Must render HTML notes exactly | System webview | Your HTML, CSS and JS run as they do in a browser. |
| Easy to maintain | **Logic in Rust**, UI in plain HTML/CSS/JS, **no bundler/npm build** | No Node build step to break. Libraries are vendored as single files. |

Ruled out: GTK4/libadwaita (looks out of place on Windows), egui/Slint (can't render
HTML), Electron (too heavy).

## 2. Library model: real folders + tags

```
~/Notes/                 ← library root (you choose it; you can have several)
├── Work/
│   ├── Projects/
│   │   ├── roadmap.html
│   │   └── spec.docx
│   └── meeting.md
├── Study/
│   └── rust-book.pdf
└── .notedeck/
    └── index.db         ← SQLite: tags, favorites, search index (safe to delete; rebuilt)
```

* Folders on disk are your categories. Everything still works without the app.
* Tags and favorites live in `index.db` and are stored by path relative to the root,
  so the library can be moved or synced (Syncthing, Dropbox, Git).
* A file watcher picks up changes you make outside the app.

## 3. File types and what you can do with each

| Type | View | Edit | Library (open source) |
|---|---|---|---|
| `.html` `.htm` | Rendered exactly, with relative CSS and images working | Source editor + live preview | built-in webview |
| `.md` | Rendered (tables, task lists, code highlighting) | Split editor + live preview | `comrak` (Rust) |
| `.txt`, code | Plain view | Edit | — |
| `.pdf` | Page view, zoom, find in page | (later) highlight and annotate | **pdf.js** (Apache-2.0) |
| `.docx` | Rendered preview | View only (see the question below) | **docx-preview** (Apache-2.0) |
| `.xlsx` `.xls` `.csv` `.ods` | Sheet grid with tabs | Small cell edits, saved back | **SheetJS CE** (Apache-2.0) |
| `.pptx` | Slide preview | View only | **pptx-browser** or similar (MIT), to be checked during the build |
| images | Viewer | — | built-in |
| other | File info + "Open with system app" | — | — |

Honest limitation: no small open-source library can do lossless round-trip *editing*
of Word or PowerPoint files. Those need LibreOffice or OnlyOffice-scale engines.
NoteDeck previews them inside the app and has a one-click "Open in LibreOffice/Word"
for real edits.

## 4. Features

1. **Sidebar**: library roots → folder tree (expand/collapse), counts, plus Favorites, Recent and Tags sections.
2. **Organize**: new folder, new note (md/html/txt), import files (copy or move), rename, drag & drop to move, delete to system trash (recoverable).
3. **Viewer pane**: picks the renderer by file type. Tabs for several open notes.
4. **Markdown and HTML editing**: split editor/preview, Ctrl+S to save, autosave option.
5. **Search** (Ctrl+K): searches file names *and* the text inside notes (HTML, MD, PDF,
   DOCX, XLSX, PPTX), using SQLite FTS5. Results show a highlighted snippet.
6. **Tags & favorites**: add tags to any file, filter by tag, star favorites.
7. **Settings**: light/dark/system theme, library roots, font size, default editor mode.

## 5. Architecture

```
src-tauri/ (Rust)
  main.rs        app setup, window, custom protocol registration
  library.rs     scan folder tree, file ops (create/rename/move/trash/import)
  protocol.rs    `notefile://` scheme serves files from the library root
                 (path-traversal checked), so relative links in HTML notes work
  db.rs          SQLite (rusqlite, bundled): tags, favorites, recent, FTS5 index
  indexer.rs     text extraction per type, background indexing
  watcher.rs     `notify` file watcher → incremental re-index + UI refresh
  markdown.rs    comrak rendering
  commands.rs    Tauri commands the UI calls
ui/ (static, no build step)
  index.html, app.css, app.js
  viewers/       html.js, markdown.js, pdf.js, docx.js, sheet.js, pptx.js
  vendor/        pdfjs, docx-preview + jszip, sheetjs, pptx viewer (pinned versions)
```

**Security**: your HTML notes run in a sandboxed iframe (scripts allowed, no
same-origin), so a note's JavaScript can never call the app's file APIs.

## 6. Build phases

| Phase | Result |
|---|---|
| 0 | Toolchain installed; empty Tauri window opens |
| 1 | Pick a library root, folder tree, HTML/MD/text/image viewing |
| 2 | Organize: new/rename/move/trash/import, drag & drop, file watcher |
| 3 | PDF, DOCX, XLSX, PPTX viewers |
| 4 | Markdown/HTML editor with live preview; XLSX cell edits |
| 5 | SQLite: tags, favorites, recent, full-text search |
| 6 | Polish: themes, shortcuts, settings; release build `.deb` / AppImage |
| 7 | Windows: `.msi`/`.exe` build (on a Windows PC or GitHub Actions CI) |

## 7. Requirements

**Linux (once, needs your password):**
```bash
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```
**Rust**: the system Rust 1.75 is too old for Tauri 2; install current Rust with rustup:
```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```
**Windows**: WebView2 is built into Windows 10/11. Building needs Rust plus MSVC Build
Tools. This can't be built or tested from this Linux machine, so the Windows build
is code-portable but untested until Phase 7.
