# NoteDeck

A lightweight desktop app (Linux and Windows) that keeps all your notes in one place:
**HTML, Markdown, LaTeX, PDF, Word, Excel, PowerPoint, OpenDocument, text and images**. Notes are
organized as real folders on disk, with tags, favorites and full-text search.

Built with Rust and [Tauri 2](https://tauri.app). It uses the web engine already on your
system (WebKitGTK on Linux, WebView2 on Windows), so it doesn't ship its own browser.

## Features

| | |
|---|---|
| **Libraries** | Add one or more folders. Subfolders are your categories. Files stay normal files. |
| **HTML notes** | Rendered exactly, with their own CSS, images and JavaScript. They run in a sandbox, so a note can't reach the app or your files. |
| **Markdown** | Rendered in Rust (comrak + syntect) with tables, task lists, footnotes and `$math$`. Split editor with live preview, formatting toolbar, outline and word count. |
| **LaTeX (.tex)** | Editor with live PDF preview, compiled by the bundled Tectonic or an installed pdflatex/xelatex/lualatex. SyncTeX jumps between source and PDF; *Export PDF* writes the result next to the source. |
| **PDF** | pdf.js viewer: page navigation, zoom, find in document, text selection. |
| **Word (.docx)** | Preview inside the app (docx-preview). Read-only. |
| **Excel (.xlsx .xls .ods .csv .tsv)** | Read in Rust (calamine), shown as a sheet grid with tabs. Click **Edit** to change cells, then Ctrl+S; xlsx/xlsm are written back with umya-spreadsheet, csv/tsv as plain text. Formulas are kept. |
| **PowerPoint (.pptx)** | Slide preview (pptx-browser), plus an optional *High-fidelity preview* via LibreOffice. |
| **.doc .odt .rtf .ppt .odp** | Converted to PDF with LibreOffice (if installed), then shown inside the app. |
| **Organize** | New note/folder, import (button or drag files from your file manager), rename (F2), drag a file onto a folder to move it, move to system trash. |
| **Search** | Ctrl+K searches file and folder names, the text inside every supported format, and companion notes, ranked together in Rust. |
| **Tags & favorites** | Tag any file, browse by tag, star favorites, recent files list. |
| **Live sync** | Changes made outside the app (other editors, sync tools) show up automatically. |

### Keyboard shortcuts

| Keys | Action |
|---|---|
| Ctrl+K / Ctrl+P | Search |
| Ctrl+E | Toggle view / edit |
| Ctrl+S | Save |
| Ctrl+N | New note in the current folder |
| F2 | Rename the open file |
| Ctrl+F | Find in PDF |
| Ctrl+B / Ctrl+I | Bold / italic (Markdown editor) |

## Where data lives

* **Your notes**: wherever you put them. NoteDeck never moves files unless you ask it to.
* **Tags, favorites, search index**: `<library>/.notedeck/index.db` (SQLite). Paths are stored
  relative to the library, so the folder can be moved or synced. If you delete this file,
  the search index is rebuilt automatically, but tags and favorites are lost.
* **Settings**: `~/.config/dev.notedeck.app/config.json` (Linux), `%APPDATA%\dev.notedeck.app\` (Windows).

## Building

### Linux (Debian / Ubuntu / Mint)

```bash
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
cargo install tauri-cli --version "^2" --locked
```

```bash
cd src-tauri
cargo run                                   # development build
cargo tauri build --bundles deb,appimage    # installers in target/release/bundle/
```

### Windows

Install [Rust](https://rustup.rs) and the *Microsoft C++ Build Tools*. WebView2 is
already part of Windows 10/11. Then run `cargo install tauri-cli --version "^2" --locked`
and `cargo tauri build` inside `src-tauri`. The `.msi` and `.exe` installers are in
`src-tauri\target\release\bundle\`.

Or push this project to GitHub: `.github/workflows/build.yml` builds the Linux and Windows
installers automatically.

LibreOffice is optional. It's only used for the old/OpenDocument formats and the
high-fidelity PowerPoint preview.

## Project layout

```
src-tauri/src/
  main.rs       app setup, custom `notefile://` protocol, command list
  commands.rs   everything the UI can ask for (files, tags, search, …)
  library.rs    folder tree, file types, file operations
  db.rs         SQLite: full-text index (FTS5), tags, favorites, recent
  indexer.rs    text extraction (HTML, MD, PDF, DOCX, PPTX, XLSX, ODT)
  watcher.rs    file-system watcher → re-index + refresh the UI
  protocol.rs   serves library files to the webview (path-checked)
  markdown.rs   Markdown → HTML, outline and word stats (comrak + syntect)
  sheets.rs     spreadsheets: read (calamine), write back (umya-spreadsheet, csv/tsv)
  latex.rs      LaTeX compiles (Tectonic or installed TeX), log parsing
  synctex.rs    source ↔ PDF position mapping
  theme.rs      custom themes
  convert.rs    LibreOffice → PDF conversion (optional, cached)
ui/             plain HTML/CSS/JS, no build step
  app.js        sidebar, tree, toolbar, search, organize actions
  viewers.js    one viewer/editor per file type
  latex.js      LaTeX editor and PDF preview
  util.js       icons, dialogs, helpers
  vendor/       pdf.js, KaTeX, docx-preview, jszip, pptx-browser (see licenses inside)
```

## Third-party libraries (bundled in `ui/vendor`)

* [pdf.js](https://github.com/mozilla/pdf.js) 4.10.38, Apache-2.0
* [docx-preview](https://github.com/VolodymyrBaydalka/docxjs) 0.4.1, Apache-2.0
* [JSZip](https://github.com/Stuk/jszip) 3.10.2, MIT
* [KaTeX](https://katex.org) 0.19.1, MIT (math in Markdown notes)
* [pptx-browser](https://www.npmjs.com/package/pptx-browser) 4.1.5, MIT. **Patched** so
  it never loads fonts from Google Fonts: `loadGoogleFontsFor` in `fonts.js` returns early,
  which keeps the app fully offline.
