//! Types that cross the Tauri IPC boundary, shared by `src-tauri` and `ui-wasm`.
//!
//! Serde only (no Tauri, no web-sys), so both a native and a wasm32 build can use it. The JSON
//! must stay identical to what the backend sends today: fields that are `&'static str` in the
//! backend are `String` here, which serializes the same way.

use serde::{Deserialize, Serialize};

/// A library root (`Config::roots`). `path` is a native path, kept as a string for the UI.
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

/// App configuration as `get_config` returns it. Unknown fields are ignored so the UI keeps
/// working when the backend grows new settings.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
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
    /// Imported JSON themes (`theme::CustomTheme` in the backend); typed in stage 2.
    pub custom_themes: Vec<serde_json::Value>,
}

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

/// One outline entry (h1–h4) from `render_markdown_full` / `render_docx`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HeadingItem {
    pub level: u8,
    pub text: String,
    /// Same value as the heading's `id` in the rendered HTML.
    pub slug: String,
    /// 0-based source line (Markdown), 0 otherwise.
    pub line: usize,
    pub index: usize,
}

/// `word_stats` and the `stats` of rendered documents.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct WordStats {
    pub words: usize,
    pub chars: usize,
    pub reading_mins: usize,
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
}
