//! Application state: configuration (library roots, settings) and per-root databases.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use tauri::{AppHandle, Manager};

use crate::db;
use crate::remote::{self, RemoteLib, RemoteSpec};
use crate::watcher::WatchHandle;

pub type Db = Arc<Mutex<Connection>>;

// Config, Root and TabRef cross the IPC boundary and live in `notedeck-types`.
pub use notedeck_types::{Config, Root};

pub struct AppState {
    pub config: Mutex<Config>,
    config_path: PathBuf,
    pub cache_dir: PathBuf,
    dbs: Mutex<HashMap<u32, Db>>,
    pub watchers: Mutex<HashMap<u32, WatchHandle>>,
    remotes: Mutex<HashMap<u32, Arc<RemoteLib>>>,
}

/// Where a library lives.
#[derive(Clone)]
pub enum Loc {
    Local(PathBuf),
    Remote(Arc<RemoteLib>),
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
            remotes: Mutex::new(HashMap::new()),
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

    fn root_string(&self, id: u32) -> Result<String, String> {
        self.config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .roots
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.path.clone())
            .ok_or_else(|| format!("Unknown library #{id}"))
    }

    pub fn is_remote(&self, id: u32) -> bool {
        self.root_string(id).map(|p| remote::is_remote(&p)).unwrap_or(false)
    }

    /// Folder of a local library. SSH libraries have none: features that only work on
    /// local folders get this error instead of touching some unrelated local path.
    pub fn root_path(&self, id: u32) -> Result<PathBuf, String> {
        let p = self.root_string(id)?;
        if remote::is_remote(&p) {
            return Err("This isn't available for libraries opened over SSH yet".into());
        }
        Ok(PathBuf::from(p))
    }

    /// The SSH library `id`, if it is one (created on first use).
    pub fn remote(&self, id: u32) -> Option<Arc<RemoteLib>> {
        let p = self.root_string(id).ok()?;
        if !remote::is_remote(&p) {
            return None;
        }
        let mut g = self.remotes.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = g.get(&id) {
            return Some(r.clone());
        }
        let spec = RemoteSpec::parse(&p)?;
        let lib = Arc::new(RemoteLib::new(id, spec, &self.cache_dir));
        g.insert(id, lib.clone());
        Some(lib)
    }

    pub fn loc(&self, id: u32) -> Result<Loc, String> {
        if let Some(r) = self.remote(id) {
            return Ok(Loc::Remote(r));
        }
        Ok(Loc::Local(self.root_path(id)?))
    }

    /// Local folder holding the library's `.notedeck` data (index, meta.json, companion
    /// notes): the library itself, or a private folder in the cache for SSH libraries.
    pub fn meta_root(&self, id: u32) -> Result<PathBuf, String> {
        match self.loc(id)? {
            Loc::Local(p) => Ok(p),
            Loc::Remote(r) => {
                std::fs::create_dir_all(&r.local).map_err(|e| e.to_string())?;
                Ok(r.local.clone())
            }
        }
    }

    /// Join a library-relative path (always '/'-separated) onto the root,
    /// refusing anything that could escape the root.
    pub fn resolve(&self, id: u32, rel: &str) -> Result<PathBuf, String> {
        let root = self.root_path(id)?;
        safe_join(&root, rel)
    }

    pub fn adjacent_sidecars(&self) -> bool {
        self.config.lock().unwrap_or_else(|e| e.into_inner()).adjacent_sidecars
    }

    pub fn db(&self, id: u32) -> Result<Db, String> {
        let mut dbs = self.dbs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(db) = dbs.get(&id) {
            return Ok(db.clone());
        }
        let root = self.meta_root(id)?;
        let adjacent = self.adjacent_sidecars() && !self.is_remote(id);
        let conn = db::open_with_sidecars(&root, adjacent).map_err(|e| format!("Cannot open index: {e}"))?;
        let db = Arc::new(Mutex::new(conn));
        dbs.insert(id, db.clone());
        Ok(db)
    }

    pub fn drop_root(&self, id: u32) {
        self.dbs.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        self.watchers.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        if let Some(r) = self.remotes.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
            r.stop();
            let _ = std::fs::remove_dir_all(&r.local);
        }
    }
}

impl Loc {
    /// A local file holding `rel`: the file itself, or a copy fetched from the server.
    /// May use the network: call it off the main thread.
    pub fn local_file(&self, rel: &str) -> Result<PathBuf, String> {
        match self {
            Loc::Local(root) => safe_join(root, rel),
            Loc::Remote(r) => r.stage(rel),
        }
    }

    /// After changing the file `local_file` returned, send it back to the server.
    pub fn commit(&self, rel: &str, local: &Path) -> Result<(), String> {
        match self {
            Loc::Local(_) => Ok(()),
            Loc::Remote(r) => r.upload(rel, local),
        }
    }

    /// Folder that plays the library root for tools that need local files (LaTeX, kernels).
    pub fn work_root(&self) -> PathBuf {
        match self {
            Loc::Local(root) => root.clone(),
            Loc::Remote(r) => r.files_dir(),
        }
    }

    pub fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
        match self {
            Loc::Local(root) => std::fs::read(safe_join(root, rel)?).map_err(|e| e.to_string()),
            Loc::Remote(r) => r.read(rel),
        }
    }

    pub fn write(&self, rel: &str, data: &[u8]) -> Result<(), String> {
        match self {
            Loc::Local(root) => std::fs::write(safe_join(root, rel)?, data).map_err(|e| e.to_string()),
            Loc::Remote(r) => r.write(rel, data),
        }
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
        assert!(!cfg.adjacent_sidecars);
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
