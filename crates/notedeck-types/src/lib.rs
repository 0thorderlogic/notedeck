//! Types that cross the Tauri IPC boundary, shared by `src-tauri` and `ui-wasm`.
//!
//! Serde only (no Tauri, no web-sys), so both a native and a wasm32 build can use it. The JSON
//! is exactly what the backend sent before the types were shared: fields that used to be
//! `&'static str` are `String` (same JSON), `Root::path` is a `String` (a `PathBuf` serializes
//! as a string), and `Option`/default/skip attributes are unchanged. Types the UI only reads
//! carry `#[serde(default)]` so a field the backend adds later cannot break old UI builds.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

// ------------------------------------------------------------------ config

/// A library root (`Config::roots`). `path` is a native path, kept as a string (a `PathBuf`
/// serializes as a string, so the JSON is the same).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Root {
    pub id: u32,
    pub path: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TabRef {
    pub root: u32,
    pub path: String,
}

/// A custom UI theme imported from a JSON file (validated by `theme::parse_theme` in the backend).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct CustomTheme {
    /// Stable id used in `Config::theme` as `custom:<id>`.
    pub id: String,
    pub name: String,
    /// "light" | "dark": the built-in palette the overrides sit on.
    pub base: String,
    /// CSS custom property (from `COLOR_KEYS`) -> validated colour.
    pub colors: BTreeMap<String, String>,
    /// CSS `font-family` value for the interface, already quoted.
    pub font_ui: Option<String>,
    /// CSS `font-family` value for code and figures, already quoted.
    pub font_mono: Option<String>,
    /// Base corner radius in px (0–16).
    pub radius: Option<u32>,
}

/// App configuration as `get_config` returns it and `config.json` stores it. Missing fields
/// take the defaults below and unknown fields are ignored, so old config files and newer
/// backends both load.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub roots: Vec<Root>,
    pub next_id: u32,
    /// "system" | "light" | "dark" | "custom:<id>"
    pub theme: String,
    pub font_size: u32,
    pub sidebar_width: u32,
    pub autosave: bool,
    pub default_editor_mode: String,
    pub open_tabs: Vec<TabRef>,
    /// "auto" | "tectonic" | "pdflatex" | "xelatex" | "lualatex"
    pub latex_engine: String,
    /// Themes imported from JSON files; `theme` selects one as `custom:<id>`.
    pub custom_themes: Vec<CustomTheme>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            roots: Vec::new(),
            next_id: 1,
            theme: "system".into(),
            font_size: 15,
            sidebar_width: 290,
            autosave: true,
            default_editor_mode: "view".into(),
            open_tabs: Vec::new(),
            latex_engine: "auto".into(),
            custom_themes: Vec::new(),
        }
    }
}

// ------------------------------------------------------------------ library

/// One entry of `list_tree` (folders first, hidden entries skipped).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Node {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    /// `library::kind_of`, or "folder".
    pub kind: String,
    pub size: u64,
    pub modified: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Node>>,
}

/// One row of the search palette: a name match or a full-text hit.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SearchResult {
    pub root: u32,
    pub path: String,
    pub name: String,
    /// `library::kind_of`, or "folder".
    pub kind: String,
    #[serde(default)]
    pub is_dir: bool,
    /// HTML-escaped snippet with <mark> around matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    /// "name" (file/folder path matched), "file" (indexed contents) or "note" (companion note).
    #[serde(default)]
    pub source: String,
}

/// `get_meta`: tags, favorite flag and companion-note flag of one file.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Meta {
    pub tags: Vec<String>,
    pub favorite: bool,
    pub has_note: bool,
}

/// A favorite / recent / tagged file (`overview`, `files_with_tag`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub root: u32,
    pub path: String,
    pub name: String,
    /// `library::kind_of`, or "folder".
    pub kind: String,
}

/// Everything the sidebar's Favorites / Recent / Tags sections need.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Overview {
    pub favorites: Vec<Entry>,
    pub recent: Vec<Entry>,
    /// (tag, number of files)
    pub tags: Vec<(String, i64)>,
}

// ------------------------------------------------------------------ rendered documents

/// One outline entry (h1–h4) from `render_markdown_full` / `render_docx`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HeadingItem {
    pub level: u8,
    pub text: String,
    /// Same value as the heading's `id` in the rendered HTML.
    pub slug: String,
    /// 0-based source line (Markdown), 0 otherwise.
    pub line: usize,
    /// Position among the outline items (and among the h1–h4 elements of the HTML).
    pub index: usize,
}

/// `word_stats` and the `stats` of rendered documents.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct WordStats {
    pub words: usize,
    pub chars: usize,
    pub reading_mins: usize,
}

/// `render_markdown_full`: HTML, outline and statistics from one parse.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Rendered {
    pub html: String,
    pub outline: Vec<HeadingItem>,
    pub stats: WordStats,
}

/// `render_docx`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DocxPreview {
    pub html: String,
    pub outline: Vec<HeadingItem>,
    pub stats: WordStats,
    /// Pass to `drop_preview` when the viewer closes.
    pub token: String,
}

/// `render_pptx`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PptxPreview {
    pub slide_count: usize,
    /// Slide size in EMU (914400 per inch).
    pub width: i64,
    pub height: i64,
    /// One HTML fragment per slide, in presentation order.
    pub slides: Vec<String>,
    /// Pass to `drop_preview` when the viewer closes.
    pub token: String,
}

// ------------------------------------------------------------------ spreadsheets

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SheetInfo {
    pub name: String,
    pub total_rows: usize,
    pub total_cols: usize,
}

/// `sheet_info`: what the viewer needs before it asks for any cells.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BookInfo {
    pub writable: bool,
    pub format: String,
    pub truncated: bool,
    pub sheets: Vec<SheetInfo>,
}

/// One non-empty cell of `read_sheet_window` / `search_sheet`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SheetCell {
    /// 0-based row index.
    pub r: usize,
    /// 0-based column index.
    pub c: usize,
    /// Display value.
    pub value: String,
    /// Formula without leading '=', when present (serialized as `null` otherwise).
    pub formula: Option<String>,
    /// "string" | "number" | "bool" | "date" | "error" | "empty"
    pub kind: String,
}

/// One edit passed to `write_sheet`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SheetEdit {
    pub sheet: String,
    /// 0-based row index.
    pub r: usize,
    /// 0-based column index.
    pub c: usize,
    pub value: String,
}

// ------------------------------------------------------------------ LaTeX

/// One compiler problem.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Diagnostic {
    /// "error" | "warning"
    pub severity: String,
    /// Library-relative path when the file is inside the library.
    pub path: Option<String>,
    /// File name as shown to the user.
    pub file: String,
    pub line: Option<u32>,
    pub message: String,
}

/// `latex_compile`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CompileResult {
    pub ok: bool,
    pub cancelled: bool,
    /// Build id; pass it to `latex_pdf`, `latex_export` and the SyncTeX commands.
    pub job: String,
    /// Engine that ran ("pdflatex", "tectonic", …).
    pub engine: String,
    pub ms: u64,
    /// True when a PDF is available for this job (possibly from an earlier, successful run).
    pub has_pdf: bool,
    /// Library-relative path of the file that was compiled (differs from the
    /// open file when it names another with `% !TEX root`).
    pub main: String,
    /// True when the buffer was not compiled because the file points at another root.
    pub redirected: bool,
    pub diagnostics: Vec<Diagnostic>,
    /// End of the compiler log.
    pub log: String,
    /// A one-line note for the status bar (e.g. Tectonic's first-run download).
    pub notice: Option<String>,
}

/// `latex_engines`: one TeX engine and whether it is installed.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct EngineInfo {
    pub name: String,
    pub available: bool,
}

/// `latex_export`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ExportResult {
    pub path: String,
    pub exists: bool,
    pub written: bool,
}

/// `latex_forward` (SyncTeX): a place in the PDF.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PdfLoc {
    pub page: u32,
    /// Left edge, bp from the page's left.
    pub x: f64,
    /// Top edge of the text, bp from the page's top.
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// `latex_inverse` (SyncTeX): a place in the source.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SourceLoc {
    pub path: String,
    pub line: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_round_trips_backend_json() {
        let json = r#"{"name":"a","path":"d/a.md","is_dir":false,"kind":"markdown","size":3,"modified":7}"#;
        let n: Node = serde_json::from_str(json).unwrap();
        assert_eq!(n.kind, "markdown");
        assert_eq!(serde_json::to_string(&n).unwrap(), json);
    }

    #[test]
    fn config_tolerates_missing_and_unknown_fields() {
        let c: Config = serde_json::from_str(r#"{"roots":[{"id":1,"path":"/x","name":"X"}],"future_field":1}"#).unwrap();
        assert_eq!(c.roots[0].name, "X");
        assert!(c.open_tabs.is_empty());
    }

    #[test]
    fn config_defaults_match_the_backend() {
        let c: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(c, Config::default());
        assert_eq!((c.next_id, c.theme.as_str(), c.font_size, c.sidebar_width), (1, "system", 15, 290));
        assert!(c.autosave);
        assert_eq!((c.default_editor_mode.as_str(), c.latex_engine.as_str()), ("view", "auto"));
        // The legacy file from before autosave / tabs / engines existed.
        let old: Config = serde_json::from_str(r#"{"roots":[],"next_id":2,"theme":"dark","font_size":16,"sidebar_width":300}"#).unwrap();
        assert!(old.autosave && old.open_tabs.is_empty() && old.custom_themes.is_empty());
        assert_eq!((old.next_id, old.theme.as_str(), old.latex_engine.as_str()), (2, "dark", "auto"));
    }

    #[test]
    fn config_round_trips_with_custom_themes() {
        let json = r##"{"roots":[{"id":3,"path":"/home/u/notes","name":"notes"}],"next_id":4,"theme":"custom:sepia","font_size":15,"sidebar_width":290,"autosave":false,"default_editor_mode":"split","open_tabs":[{"root":3,"path":"a/b.md"}],"latex_engine":"xelatex","custom_themes":[{"id":"sepia","name":"Sepia","base":"light","colors":{"--bg":"#f6f1e7"},"font_ui":"\"IBM Plex Sans\"","font_mono":null,"radius":8}]}"##;
        let c: Config = serde_json::from_str(json).unwrap();
        assert_eq!(c.custom_themes[0].colors["--bg"], "#f6f1e7");
        assert_eq!(c.custom_themes[0].radius, Some(8));
        assert!(!c.autosave);
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_value(&c).unwrap(), v);
    }

    #[test]
    fn search_result_without_snippet_omits_it() {
        let json = r#"{"root":1,"path":"a/b.md","name":"b.md","kind":"markdown","is_dir":false,"source":"name"}"#;
        let r: SearchResult = serde_json::from_str(json).unwrap();
        assert!(r.snippet.is_none());
        assert_eq!(serde_json::to_string(&r).unwrap(), json);
        let with = r#"{"root":1,"path":"a","name":"a","kind":"folder","is_dir":true,"snippet":"<mark>x</mark>","source":"file"}"#;
        let r: SearchResult = serde_json::from_str(with).unwrap();
        assert_eq!(r.snippet.as_deref(), Some("<mark>x</mark>"));
        assert_eq!(serde_json::to_string(&r).unwrap(), with);
    }

    #[test]
    fn node_children_are_optional_and_nest() {
        let json = r#"{"name":"d","path":"d","is_dir":true,"kind":"folder","size":0,"modified":1,"children":[{"name":"a","path":"d/a.md","is_dir":false,"kind":"markdown","size":3,"modified":7}]}"#;
        let n: Node = serde_json::from_str(json).unwrap();
        assert_eq!(n.children.as_ref().unwrap()[0].children, None);
        assert_eq!(serde_json::to_string(&n).unwrap(), json);
    }

    #[test]
    fn overview_and_meta_shapes() {
        let o: Overview = serde_json::from_str(
            r#"{"favorites":[{"root":1,"path":"a.md","name":"a.md","kind":"markdown"}],"recent":[],"tags":[["physics",3]]}"#,
        )
        .unwrap();
        assert_eq!(o.tags, vec![("physics".to_string(), 3)]);
        assert_eq!(o.favorites[0].kind, "markdown");
        let m: Meta = serde_json::from_str(r#"{"tags":["x"],"favorite":true,"has_note":false}"#).unwrap();
        assert!(m.favorite && !m.has_note);
    }

    #[test]
    fn sheet_cell_keeps_null_formula() {
        let json = r#"{"r":0,"c":1,"value":"3","formula":null,"kind":"number"}"#;
        let c: SheetCell = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&c).unwrap(), json);
        let e: SheetEdit = serde_json::from_str(r#"{"sheet":"S","r":1,"c":2,"value":"v"}"#).unwrap();
        assert_eq!((e.r, e.c), (1, 2));
    }

    #[test]
    fn latex_compile_result_round_trips() {
        let json = r#"{"ok":false,"cancelled":false,"job":"j1","engine":"tectonic","ms":1200,"has_pdf":true,"main":"thesis/main.tex","redirected":false,"diagnostics":[{"severity":"error","path":"thesis/main.tex","file":"main.tex","line":12,"message":"Undefined control sequence."},{"severity":"warning","path":null,"file":"","line":null,"message":"Overfull hbox"}],"log":"...","notice":null}"#;
        let r: CompileResult = serde_json::from_str(json).unwrap();
        assert_eq!(r.diagnostics.len(), 2);
        assert_eq!(r.diagnostics[0].line, Some(12));
        assert_eq!(r.diagnostics[1].path, None);
        assert!(r.notice.is_none());
        assert_eq!(serde_json::to_string(&r).unwrap(), json);
        // Missing fields fall back to defaults.
        let min: CompileResult = serde_json::from_str(r#"{"ok":true,"job":"j"}"#).unwrap();
        assert!(min.ok && min.diagnostics.is_empty());
        let loc: PdfLoc = serde_json::from_str(r#"{"page":2,"x":72.0,"y":100.5,"width":30.0,"height":9.0}"#).unwrap();
        assert_eq!(loc.page, 2);
    }

    #[test]
    fn rendered_documents_round_trip() {
        let json = r#"{"html":"<h1 id=\"a\">A</h1>","outline":[{"level":1,"text":"A","slug":"a","line":0,"index":0}],"stats":{"words":1,"chars":1,"reading_mins":1}}"#;
        let r: Rendered = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&r).unwrap(), json);
        let d: DocxPreview = serde_json::from_str(&json.replace("}}", "},\"token\":\"t\"}")).unwrap();
        assert_eq!(d.token, "t");
        let p: PptxPreview = serde_json::from_str(r#"{"slide_count":1,"width":9144000,"height":5143500,"slides":["<div/>"],"token":"t"}"#).unwrap();
        assert_eq!(p.slides.len(), 1);
    }
}
