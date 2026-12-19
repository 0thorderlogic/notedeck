//! Per-library SQLite database stored at `<root>/.notedeck/index.db`.
//! Holds the full-text index, tags, favorites and recently opened files.
//! Paths are stored relative to the library root so the folder can be moved.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

pub const META_DIR: &str = ".notedeck";

pub fn open(root: &Path) -> rusqlite::Result<Connection> {
    let dir = root.join(META_DIR);
    let _ = std::fs::create_dir_all(&dir);
    let conn = Connection::open(dir.join("index.db"))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         CREATE TABLE IF NOT EXISTS files(
             id INTEGER PRIMARY KEY,
             path TEXT NOT NULL UNIQUE,
             mtime INTEGER NOT NULL,
             size INTEGER NOT NULL);
         CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(
             name, body, tokenize = 'unicode61 remove_diacritics 2');
         CREATE TABLE IF NOT EXISTS tags(
             path TEXT NOT NULL, tag TEXT NOT NULL, PRIMARY KEY(path, tag));
         CREATE INDEX IF NOT EXISTS tags_tag ON tags(tag);
         CREATE TABLE IF NOT EXISTS favorites(path TEXT PRIMARY KEY, added INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS recent(path TEXT PRIMARY KEY, opened INTEGER NOT NULL);",
    )?;
    Ok(conn)
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------- index

pub fn file_stamp(conn: &Connection, path: &str) -> Option<(i64, i64)> {
    conn.query_row(
        "SELECT mtime, size FROM files WHERE path = ?1",
        params![path],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn upsert_file(
    conn: &Connection,
    path: &str,
    mtime: i64,
    size: i64,
    name: &str,
    body: &str,
) -> rusqlite::Result<()> {
    let existing: Option<i64> = conn
        .query_row("SELECT id FROM files WHERE path = ?1", params![path], |r| r.get(0))
        .optional()?;
    let id = match existing {
        Some(id) => {
            conn.execute(
                "UPDATE files SET mtime = ?2, size = ?3 WHERE id = ?1",
                params![id, mtime, size],
            )?;
            conn.execute("DELETE FROM fts WHERE rowid = ?1", params![id])?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO files(path, mtime, size) VALUES (?1, ?2, ?3)",
                params![path, mtime, size],
            )?;
            conn.last_insert_rowid()
        }
    };
    conn.execute(
        "INSERT INTO fts(rowid, name, body) VALUES (?1, ?2, ?3)",
        params![id, name, body],
    )?;
    Ok(())
}

/// Remove index entries for a file, or for everything under a folder.
pub fn remove_index(conn: &Connection, path: &str) -> rusqlite::Result<()> {
    let like = format!("{}/%", escape_like(path));
    conn.execute(
        "DELETE FROM fts WHERE rowid IN
            (SELECT id FROM files WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\')",
        params![path, like],
    )?;
    conn.execute(
        "DELETE FROM files WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\'",
        params![path, like],
    )?;
    Ok(())
}

pub fn all_indexed_paths(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT path FROM files")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// Remove tags / favorites / recent entries (used when a file is trashed by the app).
pub fn remove_meta(conn: &Connection, path: &str) -> rusqlite::Result<()> {
    let like = format!("{}/%", escape_like(path));
    for table in ["tags", "favorites", "recent"] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\'"),
            params![path, like],
        )?;
    }
    Ok(())
}

/// Keep tags/favorites/index attached when a file or folder is renamed or moved.
pub fn rename_path(conn: &Connection, old: &str, new: &str) -> rusqlite::Result<()> {
    let like = format!("{}/%", escape_like(old));
    let cut = old.chars().count() as i64 + 1;
    remove_index(conn, new)?;
    for table in ["files", "favorites", "recent"] {
        conn.execute(&format!("DELETE FROM {table} WHERE path = ?1"), params![new])?;
        conn.execute(
            &format!("UPDATE {table} SET path = ?2 WHERE path = ?1"),
            params![old, new],
        )?;
        conn.execute(
            &format!(
                "UPDATE OR REPLACE {table} SET path = ?2 || substr(path, ?3)
                 WHERE path LIKE ?1 ESCAPE '\\'"
            ),
            params![like, new, cut],
        )?;
    }
    conn.execute(
        "UPDATE OR REPLACE tags SET path = ?2 WHERE path = ?1",
        params![old, new],
    )?;
    conn.execute(
        "UPDATE OR REPLACE tags SET path = ?2 || substr(path, ?3) WHERE path LIKE ?1 ESCAPE '\\'",
        params![like, new, cut],
    )?;
    // Update the searchable file name for a renamed file.
    let name = new.rsplit('/').next().unwrap_or(new);
    conn.execute(
        "UPDATE fts SET name = ?2 WHERE rowid = (SELECT id FROM files WHERE path = ?1)",
        params![new, name],
    )?;
    Ok(())
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

// ---------------------------------------------------------------- search

#[derive(Serialize, Clone)]
pub struct Hit {
    pub root: u32,
    pub path: String,
    pub name: String,
    /// HTML-escaped snippet with <mark> around matches.
    pub snippet: String,
    pub score: f64,
}

fn fts_query(q: &str) -> Option<String> {
    let terms: Vec<String> = q
        .split_whitespace()
        .map(|t| t.replace('"', ""))
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\"*"))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

pub fn search(conn: &Connection, root: u32, q: &str, limit: usize) -> rusqlite::Result<Vec<Hit>> {
    let Some(query) = fts_query(q) else { return Ok(vec![]) };
    let mut stmt = conn.prepare(
        "SELECT f.path, snippet(fts, 1, char(1), char(2), '…', 14), bm25(fts, 8.0, 1.0)
         FROM fts JOIN files f ON f.id = fts.rowid
         WHERE fts MATCH ?1 ORDER BY 3 LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![query, limit as i64], |r| {
        let path: String = r.get(0)?;
        let snip: String = r.get(1)?;
        let score: f64 = r.get(2)?;
        Ok(Hit {
            root,
            name: path.rsplit('/').next().unwrap_or(&path).to_string(),
            path,
            snippet: escape_html(&snip).replace('\u{1}', "<mark>").replace('\u{2}', "</mark>"),
            score,
        })
    })?;
    rows.collect()
}

pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' | '\r' | '\t' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------- tags & favorites

pub fn get_tags(conn: &Connection, path: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT tag FROM tags WHERE path = ?1 ORDER BY tag")?;
    let rows = stmt.query_map(params![path], |r| r.get(0))?;
    rows.collect()
}

pub fn set_tags(conn: &Connection, path: &str, tags: &[String]) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM tags WHERE path = ?1", params![path])?;
    for t in tags {
        let t = t.trim().trim_start_matches('#').to_lowercase();
        if !t.is_empty() {
            conn.execute(
                "INSERT OR IGNORE INTO tags(path, tag) VALUES (?1, ?2)",
                params![path, t],
            )?;
        }
    }
    Ok(())
}

pub fn tag_counts(conn: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare("SELECT tag, count(*) FROM tags GROUP BY tag ORDER BY tag")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

pub fn paths_with_tag(conn: &Connection, tag: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT path FROM tags WHERE tag = ?1 ORDER BY path")?;
    let rows = stmt.query_map(params![tag], |r| r.get(0))?;
    rows.collect()
}

pub fn is_favorite(conn: &Connection, path: &str) -> bool {
    conn.query_row("SELECT 1 FROM favorites WHERE path = ?1", params![path], |_| Ok(()))
        .optional()
        .ok()
        .flatten()
        .is_some()
}

pub fn toggle_favorite(conn: &Connection, path: &str) -> rusqlite::Result<bool> {
    if is_favorite(conn, path) {
        conn.execute("DELETE FROM favorites WHERE path = ?1", params![path])?;
        Ok(false)
    } else {
        conn.execute(
            "INSERT INTO favorites(path, added) VALUES (?1, ?2)",
            params![path, now()],
        )?;
        Ok(true)
    }
}

pub fn favorites(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT path FROM favorites ORDER BY added DESC")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

pub fn touch_recent(conn: &Connection, path: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO recent(path, opened) VALUES (?1, ?2)
         ON CONFLICT(path) DO UPDATE SET opened = excluded.opened",
        params![path, now()],
    )?;
    conn.execute(
        "DELETE FROM recent WHERE path NOT IN (SELECT path FROM recent ORDER BY opened DESC LIMIT 30)",
        [],
    )?;
    Ok(())
}

pub fn recent(conn: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare("SELECT path, opened FROM recent ORDER BY opened DESC LIMIT 30")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}
