//! Application state: configuration (library roots, settings) and per-root databases.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::db;
use crate::watcher::WatchHandle;

pub type Db = Arc<Mutex<Connection>>;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Root {
    pub id: u32,
    pub path: PathBuf,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TabRef {
    pub root: u32,
    pub path: String,
}

fn default_true() -> bool {
    true
}

fn default_editor_mode() -> String {
    "view".into()
}

fn default_latex_engine() -> String {
    "auto".into()
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub roots: Vec<Root>,
    pub next_id: u32,
    /// "system" | "light" | "dark"
    pub theme: String,
    pub font_size: u32,
    pub sidebar_width: u32,
    #[serde(default = "default_true")]
    pub autosave: bool,
    #[serde(default = "default_editor_mode")]
    pub default_editor_mode: String,
    #[serde(default)]
    pub open_tabs: Vec<TabRef>,
    /// "auto" | "tectonic" | "pdflatex" | "xelatex" | "lualatex"
    #[serde(default = "default_latex_engine")]
    pub latex_engine: String,
    /// Themes imported from JSON files; `theme` selects one as `custom:<id>`.
    #[serde(default)]
    pub custom_themes: Vec<crate::theme::CustomTheme>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            roots: Vec::new(),
            next_id: 1,
            theme: "system".into(),
            font_size: 15,
            sidebar_width: 290,
            autosave: default_true(),
            default_editor_mode: default_editor_mode(),
            open_tabs: Vec::new(),
            latex_engine: default_latex_engine(),
            custom_themes: Vec::new(),
        }
    }
}

pub struct AppState {
    pub config: Mutex<Config>,
    config_path: PathBuf,
    pub cache_dir: PathBuf,
    dbs: Mutex<HashMap<u32, Db>>,
    pub watchers: Mutex<HashMap<u32, WatchHandle>>,
}

impl AppState {
    pub fn load(app: &AppHandle) -> Result<Self, String> {
        let config_dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
        let cache_dir = app.path().app_cache_dir().map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
        let config_path = config_dir.join("config.json");
        let config = std::fs::read_to_string(&config_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Config>(&s).ok())
            .unwrap_or_default();
        Ok(AppState {
            config: Mutex::new(config),
            config_path,
            cache_dir,
            dbs: Mutex::new(HashMap::new()),
            watchers: Mutex::new(HashMap::new()),
        })
    }

    pub fn save_config(&self) -> Result<(), String> {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let json = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
        std::fs::write(&self.config_path, json).map_err(|e| e.to_string())
    }

    pub fn roots(&self) -> Vec<Root> {
        self.config.lock().unwrap_or_else(|e| e.into_inner()).roots.clone()
    }

    pub fn root_path(&self, id: u32) -> Result<PathBuf, String> {
        self.config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .roots
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.path.clone())
            .ok_or_else(|| format!("Unknown library #{id}"))
    }

    /// Join a library-relative path (always '/'-separated) onto the root,
    /// refusing anything that could escape the root.
    pub fn resolve(&self, id: u32, rel: &str) -> Result<PathBuf, String> {
        let root = self.root_path(id)?;
        safe_join(&root, rel)
    }

    pub fn db(&self, id: u32) -> Result<Db, String> {
        let mut dbs = self.dbs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(db) = dbs.get(&id) {
            return Ok(db.clone());
        }
        let root = self.root_path(id)?;
        let conn = db::open(&root).map_err(|e| format!("Cannot open index: {e}"))?;
        let db = Arc::new(Mutex::new(conn));
        dbs.insert(id, db.clone());
        Ok(db)
    }

    pub fn drop_root(&self, id: u32) {
        self.dbs.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        self.watchers.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    }
}

/// Resolve `path` to its canonical location even if trailing segments don't exist yet,
/// walking up to the nearest existing ancestor and re-appending missing components.
fn canonicalize_allow_missing(path: &Path) -> Result<PathBuf, String> {
    let mut missing = Vec::new();
    let mut cur = path;
    loop {
        match cur.symlink_metadata() {
            Ok(_) => {
                // Rejects dangling symlinks and symlink loops rather than trusting link names.
                let mut out = cur.canonicalize().map_err(|_| "Invalid path".to_string())?;
                for part in missing.into_iter().rev() {
                    out.push(part);
                }
                return Ok(out);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let Some(name) = cur.file_name() else {
                    return Err("Invalid path".into());
                };
                missing.push(name.to_os_string());
                cur = cur.parent().ok_or_else(|| "Invalid path".to_string())?;
            }
            Err(_) => return Err("Invalid path".into()),
        }
    }
}

pub fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let canonical_root = root.canonicalize().map_err(|_| "Invalid library root".to_string())?;
    let rel = rel.trim_matches('/');
    let mut out = canonical_root.clone();
    if rel.is_empty() {
        return Ok(canonical_root);
    }
    for part in Path::new(rel).components() {
        match part {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return Err("Invalid path".into()),
        }
    }
    let resolved = canonicalize_allow_missing(&out)?;
    if !resolved.starts_with(&canonical_root) {
        return Err("Path escapes library root".into());
    }
    Ok(resolved)
}

/// Convert an absolute path inside `root` into a '/'-separated relative path.
pub fn to_rel(root: &Path, abs: &Path) -> Option<String> {
    let owned;
    let rel = match abs.strip_prefix(root) {
        Ok(r) => r,
        Err(_) => {
            let c_root = root.canonicalize().ok()?;
            owned = canonicalize_allow_missing(abs).ok()?;
            owned.strip_prefix(&c_root).ok()?
        }
    };
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("notedeck-state-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn config_deserializes_legacy_json_with_defaults() {
        let cfg: Config = serde_json::from_str(r#"{"roots":[],"next_id":2,"theme":"dark","font_size":16,"sidebar_width":300}"#).unwrap();
        assert!(cfg.autosave);
        assert_eq!(cfg.default_editor_mode, "view");
        assert!(cfg.open_tabs.is_empty());
        assert_eq!(cfg.latex_engine, "auto");
    }

    #[test]
    fn safe_join_allows_nonexistent_child_inside_root() {
        let root = temp_dir("valid");
        let joined = safe_join(&root, "nested/new-folder/note.md").unwrap();
        assert_eq!(joined, root.canonicalize().unwrap().join("nested/new-folder/note.md"));
        assert!(safe_join(&root, "../escape.md").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn safe_join_blocks_symlink_escape_and_handles_symlinked_root() {
        use std::os::unix::fs::symlink;

        let base = temp_dir("sym");
        let root = base.join("lib");
        let outside = base.join("outside");
        let root_link = base.join("lib-link");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "nope").unwrap();
        fs::write(root.join("ok.md"), "yes").unwrap();
        symlink(&outside, root.join("escape-dir")).unwrap();
        symlink(outside.join("secret.txt"), root.join("escape-file.txt")).unwrap();
        symlink(outside.join("missing.txt"), root.join("dangling-escape.txt")).unwrap();
        symlink(&root, &root_link).unwrap();

        assert!(safe_join(&root, "escape-file.txt").is_err());
        assert!(safe_join(&root, "escape-dir/secret.txt").is_err());
        assert!(safe_join(&root, "escape-dir/new/child.txt").is_err());
        assert!(safe_join(&root, "dangling-escape.txt").is_err());

        // Symlinked root itself resolves cleanly and round-trips through to_rel.
        let ok = safe_join(&root_link, "ok.md").unwrap();
        assert_eq!(ok, root.canonicalize().unwrap().join("ok.md"));
        assert_eq!(to_rel(&root_link, &ok), Some("ok.md".into()));
        let created = safe_join(&root_link, "sub/new.md").unwrap();
        assert_eq!(to_rel(&root_link, &created), Some("sub/new.md".into()));

        // Safe intra-root symlink still allowed.
        symlink(root.join("ok.md"), root.join("alias.md")).unwrap();
        assert_eq!(safe_join(&root, "alias.md").unwrap(), root.canonicalize().unwrap().join("ok.md"));

        let _ = fs::remove_dir_all(&base);
    }
}
