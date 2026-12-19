//! Watches library folders for changes made outside the app and keeps the
//! index and the UI in sync.

use std::path::PathBuf;
use std::time::Duration;

use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebounceEventResult, Debouncer};
use tauri::{AppHandle, Emitter};

use crate::db;
use crate::indexer;
use crate::library::is_hidden;
use crate::state::{to_rel, Db};

pub struct WatchHandle {
    _debouncer: Debouncer<RecommendedWatcher>,
}

pub fn watch(app: AppHandle, root_id: u32, root: PathBuf, db: Db) -> Option<WatchHandle> {
    let root_cb = root.clone();
    let mut debouncer = new_debouncer(Duration::from_millis(600), move |res: DebounceEventResult| {
        let Ok(events) = res else { return };
        let mut changed = false;
        for ev in events {
            let Some(rel) = to_rel(&root_cb, &ev.path) else { continue };
            if rel.is_empty() || rel.split('/').any(is_hidden) {
                continue;
            }
            changed = true;
            if ev.path.is_file() {
                indexer::index_file(&root_cb, &db, &ev.path);
            } else if !ev.path.exists() {
                let conn = db.lock().unwrap();
                let _ = db::remove_index(&conn, &rel);
            } else if ev.path.is_dir() {
                // A folder appeared (e.g. moved in): index its contents.
                for entry in walkdir::WalkDir::new(&ev.path).into_iter().filter_map(|e| e.ok()) {
                    if entry.file_type().is_file() {
                        indexer::index_file(&root_cb, &db, entry.path());
                    }
                }
            }
        }
        if changed {
            let _ = app.emit("library-changed", root_id);
        }
    })
    .ok()?;
    debouncer.watcher().watch(&root, RecursiveMode::Recursive).ok()?;
    Some(WatchHandle { _debouncer: debouncer })
}
