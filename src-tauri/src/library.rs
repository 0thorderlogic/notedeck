//! Folder tree scanning, file kinds and file operations.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::state::to_rel;

#[derive(Serialize, Clone)]
pub struct Node {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub kind: &'static str,
    pub size: u64,
    pub modified: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Node>>,
}

/// File category, used by the UI to choose a viewer and by the indexer.
pub fn kind_of(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" | "xhtml" => "html",
        "md" | "markdown" | "mdown" | "mkd" => "markdown",
        "pdf" => "pdf",
        "docx" => "docx",
        "xlsx" | "xlsm" | "xls" | "ods" | "csv" | "tsv" => "sheet",
        "pptx" => "pptx",
        "doc" | "odt" | "rtf" | "ppt" | "odp" | "pps" | "ppsx" => "office",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif" | "ico" => "image",
        "txt" | "text" | "log" | "json" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf"
        | "xml" | "css" | "js" | "ts" | "py" | "rs" | "c" | "h" | "cpp" | "hpp" | "java"
        | "go" | "sh" | "bash" | "sql" | "org" | "rst" | "tex" | "lua" | "rb" | "php"
        | "kt" | "swift" | "cs" => "text",
        _ => "other",
    }
}

pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.') || name.starts_with("~$")
}

fn mtime(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn stamp(path: &Path) -> Option<(i64, i64)> {
    let m = fs::metadata(path).ok()?;
    Some((mtime(&m), m.len() as i64))
}

/// Recursively list a directory, folders first, hidden entries skipped.
pub fn tree(root: &Path, dir: &Path, depth: usize) -> Vec<Node> {
    let Ok(entries) = fs::read_dir(dir) else { return vec![] };
    let mut nodes: Vec<Node> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if is_hidden(&name) {
                return None;
            }
            let path = e.path();
            let meta = fs::metadata(&path).ok()?;
            let is_dir = meta.is_dir();
            let rel = to_rel(root, &path)?;
            let children = if is_dir && depth < 64 {
                Some(tree(root, &path, depth + 1))
            } else {
                None
            };
            Some(Node {
                kind: if is_dir { "folder" } else { kind_of(&path) },
                name,
                path: rel,
                is_dir,
                size: if is_dir { 0 } else { meta.len() },
                modified: mtime(&meta),
                children,
            })
        })
        .collect();
    nodes.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| natural_key(&a.name).cmp(&natural_key(&b.name)))
    });
    nodes
}

#[derive(Debug, Eq, PartialEq)]
enum NaturalPart {
    Text(String),
    Number { stripped: String, orig_len: usize },
}

impl Ord for NaturalPart {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self, other) {
            (NaturalPart::Text(a), NaturalPart::Text(b)) => a.cmp(b),
            (
                NaturalPart::Number { stripped: sa, orig_len: la },
                NaturalPart::Number { stripped: sb, orig_len: lb },
            ) => sa
                .len()
                .cmp(&sb.len())
                .then_with(|| sa.cmp(sb))
                .then_with(|| la.cmp(lb)),
            (NaturalPart::Number { .. }, NaturalPart::Text(_)) => Ordering::Less,
            (NaturalPart::Text(_), NaturalPart::Number { .. }) => Ordering::Greater,
        }
    }
}

impl PartialOrd for NaturalPart {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn natural_key(s: &str) -> Vec<NaturalPart> {
    let mut parts = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            let mut run = String::new();
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    run.push(d);
                    chars.next();
                } else {
                    break;
                }
            }
            let orig_len = run.len();
            let stripped = run.trim_start_matches('0').to_string();
            parts.push(NaturalPart::Number { stripped, orig_len });
        } else {
            let mut text = String::new();
            while let Some(&t) = chars.peek() {
                if !t.is_ascii_digit() {
                    for lc in t.to_lowercase() {
                        text.push(lc);
                    }
                    chars.next();
                } else {
                    break;
                }
            }
            parts.push(NaturalPart::Text(text));
        }
    }
    parts
}

/// Validate a single file/folder name typed by the user.
pub fn check_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err("Name cannot be empty".into());
    }
    if name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()) {
        return Err("Name contains characters not allowed in file names: / \\ : * ? \" < > |".into());
    }
    Ok(name.to_string())
}

/// Return `dir/name`, or `dir/name (2).ext` etc. if it already exists.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for i in 2.. {
        let c = dir.join(format!("{stem} ({i}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    unreachable!()
}

pub fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(src, dst).map(|_| ())
    }
}

/// Move, falling back to copy + delete when crossing file systems.
pub fn move_path(src: &Path, dst: &Path) -> std::io::Result<()> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_recursive(src, dst)?;
    if src.is_dir() {
        fs::remove_dir_all(src)
    } else {
        fs::remove_file(src)
    }
}

pub fn note_template(kind: &str, title: &str) -> (&'static str, String) {
    match kind {
        "html" => (
            "html",
            format!(
                "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{title}</title>\n<style>\n  body {{ font-family: system-ui, sans-serif; max-width: 760px; margin: 2rem auto; padding: 0 1rem; line-height: 1.6; }}\n</style>\n</head>\n<body>\n<h1>{title}</h1>\n<p></p>\n</body>\n</html>\n"
            ),
        ),
        "txt" => ("txt", String::new()),
        _ => ("md", format!("# {title}\n\n")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_key_sorts_numbers_case_insensitively_without_overflow() {
        let mut names = vec![
            "Note 10.md",
            "note 2.md",
            "Note 1.md",
            "Note 100.md",
            "Note 02.md",
            "alpha.md",
        ];
        names.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)));
        assert_eq!(
            names,
            vec!["alpha.md", "Note 1.md", "note 2.md", "Note 02.md", "Note 10.md", "Note 100.md"]
        );

        let huge_a = format!("item {}.md", "9".repeat(80));
        let huge_b = format!("item 1{}.md", "0".repeat(80));
        assert!(natural_key(&huge_a) < natural_key(&huge_b));
    }
}
