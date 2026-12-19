//! Per-library SQLite database stored at `<root>/.notedeck/index.db`.
//! Holds the full-text index, companion file notes, tags, favorites and recently opened files.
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
    init_schema(&conn)?;
    Ok(conn)
}

fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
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
         CREATE TABLE IF NOT EXISTS file_notes(
             path TEXT PRIMARY KEY,
             body TEXT NOT NULL,
             updated INTEGER NOT NULL);
         CREATE VIRTUAL TABLE IF NOT EXISTS notes_fts USING fts5(
             path UNINDEXED, name, body, tokenize = 'unicode61 remove_diacritics 2');
         CREATE TABLE IF NOT EXISTS tags(
             path TEXT NOT NULL, tag TEXT NOT NULL, PRIMARY KEY(path, tag));
         CREATE INDEX IF NOT EXISTS tags_tag ON tags(tag);
         CREATE TABLE IF NOT EXISTS favorites(path TEXT PRIMARY KEY, added INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS recent(path TEXT PRIMARY KEY, opened INTEGER NOT NULL);",
    )?;
    Ok(())
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn child_prefix(path: &str) -> (i64, String) {
    let prefix = format!("{path}/");
    let len = path.chars().count() as i64 + 1;
    (len, prefix)
}

fn file_name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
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
    let (prefix_len, prefix) = child_prefix(path);
    conn.execute(
        "DELETE FROM fts WHERE rowid IN
            (SELECT id FROM files WHERE path = ?1 OR substr(path, 1, ?2) = ?3)",
        params![path, prefix_len, prefix],
    )?;
    conn.execute(
        "DELETE FROM files WHERE path = ?1 OR substr(path, 1, ?2) = ?3",
        params![path, prefix_len, prefix],
    )?;
    Ok(())
}

pub fn all_indexed_paths(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT path FROM files")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// Remove tags / favorites / recent / companion notes entries (used when a file is trashed by the app).
pub fn remove_meta(conn: &Connection, path: &str) -> rusqlite::Result<()> {
    let (prefix_len, prefix) = child_prefix(path);
    for table in ["tags", "favorites", "recent", "file_notes", "notes_fts"] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE path = ?1 OR substr(path, 1, ?2) = ?3"),
            params![path, prefix_len, prefix],
        )?;
    }
    Ok(())
}

/// Keep tags/favorites/recent/file_notes/index attached when a file or folder is renamed or moved.
/// Runs inside a single SQLite transaction, preserves `files.id`, and handles case-only renames safely.
pub fn rename_path(conn: &mut Connection, old: &str, new: &str) -> rusqlite::Result<()> {
    if old == new {
        return Ok(());
    }
    let case_only = old.eq_ignore_ascii_case(new);
    let (old_len, old_prefix) = child_prefix(old);
    let (new_len, new_prefix) = child_prefix(new);
    let new_name = file_name_of(new);

    let tx = conn.transaction()?;

    if !case_only {
        // Clear any stale entries at the destination before moving rows there.
        tx.execute(
            "DELETE FROM fts WHERE rowid IN
                (SELECT id FROM files WHERE path = ?1 OR substr(path, 1, ?2) = ?3)",
            params![new, new_len, new_prefix],
        )?;
        tx.execute(
            "DELETE FROM files WHERE path = ?1 OR substr(path, 1, ?2) = ?3",
            params![new, new_len, new_prefix],
        )?;
        for table in ["favorites", "recent", "file_notes", "notes_fts"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE path = ?1 OR substr(path, 1, ?2) = ?3"),
                params![new, new_len, new_prefix],
            )?;
        }
    }

    // Update `files` using plain UPDATE so `files.id` (and thus `fts.rowid`) never changes.
    tx.execute(
        "UPDATE files SET path = ?2 WHERE path = ?1",
        params![old, new],
    )?;
    tx.execute(
        "UPDATE files SET path = ?1 || substr(path, ?2) WHERE substr(path, 1, ?2) = ?3",
        params![new, old_len, old_prefix],
    )?;

    // Update searchable file name for a directly renamed file.
    tx.execute(
        "UPDATE fts SET name = ?2 WHERE rowid = (SELECT id FROM files WHERE path = ?1)",
        params![new, new_name],
    )?;

    for table in ["favorites", "recent", "file_notes"] {
        tx.execute(
            &format!("UPDATE {table} SET path = ?2 WHERE path = ?1"),
            params![old, new],
        )?;
        tx.execute(
            &format!("UPDATE {table} SET path = ?1 || substr(path, ?2) WHERE substr(path, 1, ?2) = ?3"),
            params![new, old_len, old_prefix],
        )?;
    }

    // Keep companion note FTS entries in sync.
    tx.execute(
        "UPDATE notes_fts SET path = ?2, name = ?3 WHERE path = ?1",
        params![old, new, new_name],
    )?;
    tx.execute(
        "UPDATE notes_fts SET path = ?1 || substr(path, ?2) WHERE substr(path, 1, ?2) = ?3",
        params![new, old_len, old_prefix],
    )?;

    tx.execute(
        "UPDATE OR REPLACE tags SET path = ?2 WHERE path = ?1",
        params![old, new],
    )?;
    tx.execute(
        "UPDATE OR REPLACE tags SET path = ?1 || substr(path, ?2) WHERE substr(path, 1, ?2) = ?3",
        params![new, old_len, old_prefix],
    )?;

    tx.commit()?;
    Ok(())
}

// ---------------------------------------------------------------- companion file notes

pub fn has_file_note(conn: &Connection, path: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM file_notes WHERE path = ?1",
        params![path],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

pub fn get_file_note(conn: &Connection, path: &str) -> rusqlite::Result<String> {
    let body = conn
        .query_row(
            "SELECT body FROM file_notes WHERE path = ?1",
            params![path],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    Ok(body.unwrap_or_default())
}

/// Save a companion note for `path`. Empty/whitespace-only bodies delete the note and its FTS entry.
/// Returns `true` if a non-empty note is stored.
pub fn save_file_note(conn: &mut Connection, path: &str, body: &str) -> rusqlite::Result<bool> {
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM notes_fts WHERE path = ?1", params![path])?;
    if body.trim().is_empty() {
        tx.execute("DELETE FROM file_notes WHERE path = ?1", params![path])?;
        tx.commit()?;
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO file_notes(path, body, updated) VALUES (?1, ?2, ?3)
         ON CONFLICT(path) DO UPDATE SET body = excluded.body, updated = excluded.updated",
        params![path, body, now()],
    )?;
    tx.execute(
        "INSERT INTO notes_fts(path, name, body) VALUES (?1, ?2, ?3)",
        params![path, file_name_of(path), body],
    )?;
    tx.commit()?;
    Ok(true)
}

// ---------------------------------------------------------------- search

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Hit {
    pub root: u32,
    pub path: String,
    pub name: String,
    /// HTML-escaped snippet with <mark> around matches.
    pub snippet: String,
    pub score: f64,
    /// "file" for indexed file content, "note" for companion file_notes content.
    pub source: &'static str,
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
    let mut hits = Vec::new();
    {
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
                name: file_name_of(&path).to_string(),
                path,
                snippet: escape_html(&snip).replace('\u{1}', "<mark>").replace('\u{2}', "</mark>"),
                score,
                source: "file",
            })
        })?;
        for row in rows {
            hits.push(row?);
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT path, snippet(notes_fts, 2, char(1), char(2), '…', 14), bm25(notes_fts, 0.0, 4.0, 1.5)
             FROM notes_fts
             WHERE notes_fts MATCH ?1 ORDER BY 3 LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![query, limit as i64], |r| {
            let path: String = r.get(0)?;
            let snip: String = r.get(1)?;
            let score: f64 = r.get(2)?;
            Ok(Hit {
                root,
                name: file_name_of(&path).to_string(),
                path,
                snippet: escape_html(&snip).replace('\u{1}', "<mark>").replace('\u{2}', "</mark>"),
                score,
                source: "note",
            })
        })?;
        for row in rows {
            hits.push(row?);
        }
    }
    hits.sort_by(|a, b| a.score.partial_cmp(&b.score).unwrap_or(std::cmp::Ordering::Equal));
    hits.truncate(limit);
    Ok(hits)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        conn
    }

    #[test]
    fn rename_preserves_file_id_and_updates_all_tables() {
        let mut conn = mem_db();
        upsert_file(&conn, "dir/Alpha.md", 10, 20, "Alpha.md", "hello quantum world").unwrap();
        let orig_id: i64 = conn
            .query_row("SELECT id FROM files WHERE path = 'dir/Alpha.md'", [], |r| r.get(0))
            .unwrap();
        set_tags(&conn, "dir/Alpha.md", &["work".into(), "physics".into()]).unwrap();
        assert!(toggle_favorite(&conn, "dir/Alpha.md").unwrap());
        touch_recent(&conn, "dir/Alpha.md").unwrap();
        assert!(save_file_note(&mut conn, "dir/Alpha.md", "companion remark zeppelin").unwrap());

        rename_path(&mut conn, "dir/Alpha.md", "dir/Beta.md").unwrap();

        let new_id: i64 = conn
            .query_row("SELECT id FROM files WHERE path = 'dir/Beta.md'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(orig_id, new_id);

        let fts_name: String = conn
            .query_row("SELECT name FROM fts WHERE rowid = ?1", params![new_id], |r| r.get(0))
            .unwrap();
        assert_eq!(fts_name, "Beta.md");
        assert_eq!(get_tags(&conn, "dir/Beta.md").unwrap(), vec!["physics", "work"]);
        assert!(is_favorite(&conn, "dir/Beta.md"));
        assert!(!is_favorite(&conn, "dir/Alpha.md"));
        assert_eq!(recent(&conn).unwrap()[0].0, "dir/Beta.md");
        assert_eq!(get_file_note(&conn, "dir/Beta.md").unwrap(), "companion remark zeppelin");
        assert!(has_file_note(&conn, "dir/Beta.md"));
        assert!(!has_file_note(&conn, "dir/Alpha.md"));

        // Both file name and companion note should be searchable under the new path.
        let name_hits = search(&conn, 1, "Beta", 10).unwrap();
        assert!(name_hits.iter().any(|h| h.path == "dir/Beta.md" && h.source == "file"));
        let note_hits = search(&conn, 1, "zeppelin", 10).unwrap();
        assert!(note_hits.iter().any(|h| h.path == "dir/Beta.md" && h.source == "note"));
    }

    #[test]
    fn rename_case_only_preserves_data_and_id() {
        let mut conn = mem_db();
        upsert_file(&conn, "Notes/ReadMe.md", 1, 2, "ReadMe.md", "case test body").unwrap();
        let orig_id: i64 = conn
            .query_row("SELECT id FROM files WHERE path = 'Notes/ReadMe.md'", [], |r| r.get(0))
            .unwrap();
        save_file_note(&mut conn, "Notes/ReadMe.md", "secret note marker").unwrap();
        toggle_favorite(&conn, "Notes/ReadMe.md").unwrap();

        rename_path(&mut conn, "Notes/ReadMe.md", "Notes/readme.md").unwrap();

        let new_id: i64 = conn
            .query_row("SELECT id FROM files WHERE path = 'Notes/readme.md'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(orig_id, new_id);
        let fts_name: String = conn
            .query_row("SELECT name FROM fts WHERE rowid = ?1", params![new_id], |r| r.get(0))
            .unwrap();
        assert_eq!(fts_name, "readme.md");
        assert!(is_favorite(&conn, "Notes/readme.md"));
        assert_eq!(get_file_note(&conn, "Notes/readme.md").unwrap(), "secret note marker");
    }

    #[test]
    fn rename_folder_case_only_and_prefix_safety() {
        let mut conn = mem_db();
        upsert_file(&conn, "Docs/a.md", 1, 2, "a.md", "alpha").unwrap();
        upsert_file(&conn, "Docs2/b.md", 1, 2, "b.md", "beta").unwrap();
        save_file_note(&mut conn, "Docs/a.md", "note on a").unwrap();
        save_file_note(&mut conn, "Docs2/b.md", "note on b").unwrap();

        rename_path(&mut conn, "Docs", "docs").unwrap();

        let paths = all_indexed_paths(&conn).unwrap();
        assert!(paths.contains(&"docs/a.md".to_string()));
        assert!(paths.contains(&"Docs2/b.md".to_string()));
        assert_eq!(get_file_note(&conn, "docs/a.md").unwrap(), "note on a");
        assert_eq!(get_file_note(&conn, "Docs2/b.md").unwrap(), "note on b");
    }

    #[test]
    fn file_notes_crud_fts_and_remove_meta() {
        let mut conn = mem_db();
        assert!(!has_file_note(&conn, "paper.pdf"));
        assert_eq!(get_file_note(&conn, "paper.pdf").unwrap(), "");

        assert!(save_file_note(&mut conn, "paper.pdf", "Key insight: eigenvalues <lambda>").unwrap());
        assert!(has_file_note(&conn, "paper.pdf"));
        assert_eq!(get_file_note(&conn, "paper.pdf").unwrap(), "Key insight: eigenvalues <lambda>");

        let hits = search(&conn, 7, "eigenvalues", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].root, 7);
        assert_eq!(hits[0].path, "paper.pdf");
        assert_eq!(hits[0].source, "note");
        assert!(hits[0].snippet.contains("<mark>eigenvalues</mark>"));
        assert!(hits[0].snippet.contains("&lt;lambda&gt;"));

        // Updating replaces old FTS entry.
        assert!(save_file_note(&mut conn, "paper.pdf", "Updated eigenvector note").unwrap());
        assert!(search(&conn, 7, "eigenvalues", 10).unwrap().is_empty());
        assert_eq!(search(&conn, 7, "eigenvector", 10).unwrap().len(), 1);

        // remove_meta cleans up note + FTS entry.
        remove_meta(&conn, "paper.pdf").unwrap();
        assert!(!has_file_note(&conn, "paper.pdf"));
        assert!(search(&conn, 7, "eigenvector", 10).unwrap().is_empty());

        // Whitespace-only save deletes existing note.
        assert!(save_file_note(&mut conn, "doc.md", "temporary").unwrap());
        assert!(!save_file_note(&mut conn, "doc.md", "   \n  ").unwrap());
        assert!(!has_file_note(&conn, "doc.md"));
        assert!(search(&conn, 1, "temporary", 10).unwrap().is_empty());
    }
}
