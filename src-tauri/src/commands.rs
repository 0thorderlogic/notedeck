//! Tauri commands called from the UI. All paths are (root id, '/'-relative path).

use std::fs;
use std::path::PathBuf;

use serde::Serialize;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::library::{self, check_name, move_path, unique_path, Node};
use crate::state::{to_rel, AppState, Config, Root};
use crate::{convert, db, indexer, markdown, watcher};

type R<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

fn parent_rel(rel: &str) -> String {
    rel.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default()
}

/// Start the watcher and a background full index for a library.
pub fn activate_root(app: &AppHandle, root: &Root) {
    let state = app.state::<AppState>();
    let Ok(db) = state.db(root.id) else { return };
    if let Some(h) = watcher::watch(app.clone(), root.id, root.path.clone(), db.clone()) {
        state.watchers.lock().unwrap().insert(root.id, h);
    }
    let path = root.path.clone();
    let app2 = app.clone();
    let id = root.id;
    std::thread::spawn(move || {
        indexer::index_root(&path, &db);
        let _ = app2.emit("index-done", id);
    });
}

// ------------------------------------------------------------------ config

#[tauri::command]
pub fn get_config(state: State<AppState>) -> Config {
    state.config.lock().unwrap().clone()
}

#[tauri::command]
pub fn set_settings(state: State<AppState>, theme: Option<String>, font_size: Option<u32>, sidebar_width: Option<u32>) -> R<()> {
    {
        let mut c = state.config.lock().unwrap();
        if let Some(t) = theme {
            c.theme = t;
        }
        if let Some(f) = font_size {
            c.font_size = f.clamp(10, 28);
        }
        if let Some(w) = sidebar_width {
            c.sidebar_width = w.clamp(180, 600);
        }
    }
    state.save_config()
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .set_title("Choose a library folder")
        .blocking_pick_folder()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn pick_files(app: AppHandle) -> Vec<String> {
    app.dialog()
        .file()
        .set_title("Import files")
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

#[tauri::command]
pub fn add_root(app: AppHandle, state: State<AppState>, path: String) -> R<Root> {
    let path = PathBuf::from(&path);
    let path = fs::canonicalize(&path).map_err(|_| "Folder not found".to_string())?;
    if !path.is_dir() {
        return Err("Not a folder".into());
    }
    let root = {
        let mut c = state.config.lock().unwrap();
        if let Some(r) = c.roots.iter().find(|r| r.path == path) {
            return Ok(r.clone());
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
        let root = Root { id: c.next_id, path, name };
        c.next_id += 1;
        c.roots.push(root.clone());
        root
    };
    state.save_config()?;
    activate_root(&app, &root);
    Ok(root)
}

#[tauri::command]
pub fn remove_root(state: State<AppState>, id: u32) -> R<()> {
    state.config.lock().unwrap().roots.retain(|r| r.id != id);
    state.drop_root(id);
    state.save_config()
}

#[tauri::command]
pub fn rename_root(state: State<AppState>, id: u32, name: String) -> R<()> {
    if let Some(r) = state.config.lock().unwrap().roots.iter_mut().find(|r| r.id == id) {
        r.name = name.trim().to_string();
    }
    state.save_config()
}

// ------------------------------------------------------------------ browsing & files

#[tauri::command]
pub async fn list_tree(state: State<'_, AppState>, root: u32) -> R<Vec<Node>> {
    let path = state.root_path(root)?;
    Ok(library::tree(&path, &path, 0))
}

#[tauri::command]
pub async fn read_text(state: State<'_, AppState>, root: u32, path: String) -> R<String> {
    let abs = state.resolve(root, &path)?;
    let bytes = fs::read(&abs).map_err(e)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[tauri::command]
pub async fn write_text(state: State<'_, AppState>, root: u32, path: String, content: String) -> R<()> {
    let abs = state.resolve(root, &path)?;
    fs::write(&abs, content).map_err(e)
}

#[tauri::command]
pub async fn read_bytes(state: State<'_, AppState>, root: u32, path: String) -> R<Response> {
    let abs = state.resolve(root, &path)?;
    Ok(Response::new(fs::read(&abs).map_err(e)?))
}

/// Raw-body command: JS calls `invoke('write_bytes', uint8array, { headers: { root, path } })`.
#[tauri::command]
pub async fn write_bytes(state: State<'_, AppState>, request: Request<'_>) -> R<()> {
    let InvokeBody::Raw(data) = request.body() else {
        return Err("expected raw bytes".into());
    };
    let h = request.headers();
    let root: u32 = h.get("root").and_then(|v| v.to_str().ok()).and_then(|s| s.parse().ok()).ok_or("missing root")?;
    let path = h.get("path").and_then(|v| v.to_str().ok()).ok_or("missing path")?;
    let path = percent_encoding::percent_decode_str(path).decode_utf8_lossy().into_owned();
    let abs = state.resolve(root, &path)?;
    fs::write(abs, data).map_err(e)
}

#[tauri::command]
pub fn create_folder(state: State<AppState>, root: u32, parent: String, name: String) -> R<String> {
    let name = check_name(&name)?;
    let dir = state.resolve(root, &parent)?;
    let target = dir.join(&name);
    if target.exists() {
        return Err(format!("“{name}” already exists"));
    }
    fs::create_dir_all(&target).map_err(e)?;
    Ok(to_rel(&state.root_path(root)?, &target).unwrap_or_default())
}

#[tauri::command]
pub fn create_note(state: State<AppState>, root: u32, parent: String, name: String, kind: String) -> R<String> {
    let name = check_name(&name)?;
    let title = name.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or(name.clone());
    let (ext, content) = library::note_template(&kind, &db::escape_html(&title));
    let file_name = if name.to_lowercase().ends_with(&format!(".{ext}")) { name } else { format!("{name}.{ext}") };
    let dir = state.resolve(root, &parent)?;
    let target = dir.join(&file_name);
    if target.exists() {
        return Err(format!("“{file_name}” already exists"));
    }
    fs::write(&target, content).map_err(e)?;
    Ok(to_rel(&state.root_path(root)?, &target).unwrap_or_default())
}

#[tauri::command]
pub fn rename_entry(state: State<AppState>, root: u32, path: String, new_name: String) -> R<String> {
    let name = check_name(&new_name)?;
    let src = state.resolve(root, &path)?;
    let dst = src.parent().ok_or("Cannot rename library root")?.join(&name);
    if dst == src {
        return Ok(path);
    }
    if dst.exists() && !dst.to_string_lossy().eq_ignore_ascii_case(&src.to_string_lossy()) {
        return Err(format!("“{name}” already exists"));
    }
    fs::rename(&src, &dst).map_err(e)?;
    let new_rel = to_rel(&state.root_path(root)?, &dst).unwrap_or_default();
    let db = state.db(root)?;
    let conn = db.lock().unwrap();
    db::rename_path(&conn, &path, &new_rel).map_err(e)?;
    Ok(new_rel)
}

#[tauri::command]
pub fn move_entry(state: State<AppState>, root: u32, path: String, dest_dir: String) -> R<String> {
    if path.is_empty() {
        return Err("Cannot move library root".into());
    }
    if dest_dir == path || dest_dir.starts_with(&format!("{path}/")) {
        return Err("Cannot move a folder into itself".into());
    }
    if parent_rel(&path) == dest_dir {
        return Ok(path);
    }
    let src = state.resolve(root, &path)?;
    let dir = state.resolve(root, &dest_dir)?;
    let name = src.file_name().ok_or("bad path")?.to_string_lossy().into_owned();
    let dst = unique_path(&dir, &name);
    move_path(&src, &dst).map_err(e)?;
    let new_rel = to_rel(&state.root_path(root)?, &dst).unwrap_or_default();
    let db = state.db(root)?;
    let conn = db.lock().unwrap();
    db::rename_path(&conn, &path, &new_rel).map_err(e)?;
    Ok(new_rel)
}

#[tauri::command]
pub fn trash_entry(state: State<AppState>, root: u32, path: String) -> R<()> {
    if path.is_empty() {
        return Err("Cannot delete library root".into());
    }
    let abs = state.resolve(root, &path)?;
    trash::delete(&abs).map_err(|err| format!("Could not move to trash: {err}"))?;
    let db = state.db(root)?;
    let conn = db.lock().unwrap();
    let _ = db::remove_meta(&conn, &path);
    let _ = db::remove_index(&conn, &path);
    Ok(())
}

#[tauri::command]
pub async fn import_files(state: State<'_, AppState>, root: u32, dest_dir: String, files: Vec<String>, mode: String) -> R<Vec<String>> {
    let root_path = state.root_path(root)?;
    let dir = state.resolve(root, &dest_dir)?;
    let mut out = Vec::new();
    for f in files {
        let src = PathBuf::from(&f);
        // Already inside this library: treat as a move within the library.
        if let Ok(canon) = fs::canonicalize(&src) {
            if canon.starts_with(&root_path) && mode != "copy" {
                continue;
            }
        }
        let Some(name) = src.file_name() else { continue };
        let dst = unique_path(&dir, &name.to_string_lossy());
        let res = if mode == "move" { move_path(&src, &dst) } else { library::copy_recursive(&src, &dst) };
        res.map_err(|err| format!("{f}: {err}"))?;
        if let Some(rel) = to_rel(&root_path, &dst) {
            out.push(rel);
        }
    }
    Ok(out)
}

#[tauri::command]
pub fn open_external(app: AppHandle, state: State<AppState>, root: u32, path: String) -> R<()> {
    let abs = state.resolve(root, &path)?;
    app.opener().open_path(abs.to_string_lossy(), None::<&str>).map_err(e)
}

#[tauri::command]
pub fn reveal(app: AppHandle, state: State<AppState>, root: u32, path: String) -> R<()> {
    let abs = state.resolve(root, &path)?;
    app.opener().reveal_item_in_dir(abs).map_err(e)
}

#[tauri::command]
pub fn render_markdown(text: String) -> String {
    markdown::render(&text)
}

#[tauri::command]
pub fn markdown_css() -> &'static str {
    markdown::PAGE_CSS
}

#[tauri::command]
pub async fn convert_to_pdf(state: State<'_, AppState>, root: u32, path: String) -> R<Response> {
    let abs = state.resolve(root, &path)?;
    let pdf = convert::to_pdf(&abs, &state.cache_dir)?;
    Ok(Response::new(fs::read(pdf).map_err(e)?))
}

#[tauri::command]
pub fn has_libreoffice() -> bool {
    convert::find_soffice().is_some()
}

// ------------------------------------------------------------------ search, tags, favorites

#[tauri::command]
pub async fn search(state: State<'_, AppState>, query: String) -> R<Vec<db::Hit>> {
    let mut hits = Vec::new();
    for root in state.roots() {
        let Ok(db) = state.db(root.id) else { continue };
        let conn = db.lock().unwrap();
        hits.extend(db::search(&conn, root.id, &query, 60).unwrap_or_default());
    }
    hits.sort_by(|a, b| a.score.partial_cmp(&b.score).unwrap_or(std::cmp::Ordering::Equal));
    hits.truncate(80);
    Ok(hits)
}

#[derive(Serialize)]
pub struct Meta {
    tags: Vec<String>,
    favorite: bool,
}

#[tauri::command]
pub fn get_meta(state: State<AppState>, root: u32, path: String) -> R<Meta> {
    let db = state.db(root)?;
    let conn = db.lock().unwrap();
    Ok(Meta { tags: db::get_tags(&conn, &path).map_err(e)?, favorite: db::is_favorite(&conn, &path) })
}

#[tauri::command]
pub fn set_tags(state: State<AppState>, root: u32, path: String, tags: Vec<String>) -> R<Vec<String>> {
    let db = state.db(root)?;
    let conn = db.lock().unwrap();
    db::set_tags(&conn, &path, &tags).map_err(e)?;
    db::get_tags(&conn, &path).map_err(e)
}

#[tauri::command]
pub fn toggle_favorite(state: State<AppState>, root: u32, path: String) -> R<bool> {
    let db = state.db(root)?;
    let conn = db.lock().unwrap();
    db::toggle_favorite(&conn, &path).map_err(e)
}

#[tauri::command]
pub fn touch_recent(state: State<AppState>, root: u32, path: String) -> R<()> {
    let db = state.db(root)?;
    let conn = db.lock().unwrap();
    db::touch_recent(&conn, &path).map_err(e)
}

#[derive(Serialize)]
pub struct Entry {
    root: u32,
    path: String,
    name: String,
    kind: &'static str,
}

fn entry(state: &AppState, root: u32, path: String) -> Option<Entry> {
    let abs = state.resolve(root, &path).ok()?;
    if !abs.exists() {
        return None;
    }
    let kind = if abs.is_dir() { "folder" } else { library::kind_of(&abs) };
    Some(Entry { root, name: path.rsplit('/').next().unwrap_or(&path).to_string(), path, kind })
}

#[derive(Serialize)]
pub struct Overview {
    favorites: Vec<Entry>,
    recent: Vec<Entry>,
    tags: Vec<(String, i64)>,
}

/// Everything the sidebar's Favorites / Recent / Tags sections need.
#[tauri::command]
pub fn overview(state: State<AppState>) -> Overview {
    let mut favorites = Vec::new();
    let mut recent: Vec<(i64, Entry)> = Vec::new();
    let mut tags: std::collections::BTreeMap<String, i64> = Default::default();
    for root in state.roots() {
        let Ok(db) = state.db(root.id) else { continue };
        let (favs, recs, tcs) = {
            let conn = db.lock().unwrap();
            (db::favorites(&conn).unwrap_or_default(), db::recent(&conn).unwrap_or_default(), db::tag_counts(&conn).unwrap_or_default())
        };
        favorites.extend(favs.into_iter().filter_map(|p| entry(&state, root.id, p)));
        recent.extend(recs.into_iter().filter_map(|(p, t)| entry(&state, root.id, p).map(|e| (t, e))));
        for (t, c) in tcs {
            *tags.entry(t).or_default() += c;
        }
    }
    recent.sort_by(|a, b| b.0.cmp(&a.0));
    Overview { favorites, recent: recent.into_iter().take(12).map(|(_, e)| e).collect(), tags: tags.into_iter().collect() }
}

#[tauri::command]
pub fn files_with_tag(state: State<AppState>, tag: String) -> Vec<Entry> {
    let mut out = Vec::new();
    for root in state.roots() {
        let Ok(db) = state.db(root.id) else { continue };
        let paths = {
            let conn = db.lock().unwrap();
            db::paths_with_tag(&conn, &tag).unwrap_or_default()
        };
        out.extend(paths.into_iter().filter_map(|p| entry(&state, root.id, p)));
    }
    out
}

#[tauri::command]
pub fn reindex(app: AppHandle, state: State<AppState>, root: u32) -> R<()> {
    let path = state.root_path(root)?;
    let db = state.db(root)?;
    std::thread::spawn(move || {
        indexer::index_root(&path, &db);
        let _ = app.emit("index-done", root);
    });
    Ok(())
}
