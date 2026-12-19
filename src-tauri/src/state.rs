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

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub roots: Vec<Root>,
    pub next_id: u32,
    /// "system" | "light" | "dark"
    pub theme: String,
    pub font_size: u32,
    pub sidebar_width: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            roots: Vec::new(),
            next_id: 1,
            theme: "system".into(),
            font_size: 15,
            sidebar_width: 290,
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
        let cfg = self.config.lock().unwrap().clone();
        let json = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
        std::fs::write(&self.config_path, json).map_err(|e| e.to_string())
    }

    pub fn roots(&self) -> Vec<Root> {
        self.config.lock().unwrap().roots.clone()
    }

    pub fn root_path(&self, id: u32) -> Result<PathBuf, String> {
        self.config
            .lock()
            .unwrap()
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
        let mut dbs = self.dbs.lock().unwrap();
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
        self.dbs.lock().unwrap().remove(&id);
        self.watchers.lock().unwrap().remove(&id);
    }
}

pub fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim_matches('/');
    let mut out = root.to_path_buf();
    if rel.is_empty() {
        return Ok(out);
    }
    for part in Path::new(rel).components() {
        match part {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return Err("Invalid path".into()),
        }
    }
    Ok(out)
}

/// Convert an absolute path inside `root` into a '/'-separated relative path.
pub fn to_rel(root: &Path, abs: &Path) -> Option<String> {
    let rel = abs.strip_prefix(root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    Some(parts.join("/"))
}
