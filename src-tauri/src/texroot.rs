//! Find the main file of a multi-file LaTeX document: the `.tex` file with `\documentclass`
//! that pulls in a given file through `\input`, `\include`, `\subfile`, `\import` or
//! `\subimport` (directly or through other included files). Used when the file being edited
//! has no `\documentclass` and no `% !TEX root` comment.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::library::is_hidden;

const MAX_FILES: usize = 4000;
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 10;
/// Results are reused this long, so live preview doesn't rescan on every keystroke.
const CACHE_FOR: Duration = Duration::from_secs(20);

/// Text without `%` comments (a `\%` is kept).
fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        let b = line.as_bytes();
        let mut cut = b.len();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 2,
                b'%' => {
                    cut = i;
                    break;
                }
                _ => i += 1,
            }
        }
        out.push_str(&line[..cut.min(line.len())]);
        out.push('\n');
    }
    out
}

/// Read `{...}` starting at `i` (after optional spaces and one `[...]`); returns (content, end).
fn brace_arg(s: &str, mut i: usize) -> Option<(String, usize)> {
    let b = s.as_bytes();
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\n') {
        i += 1;
    }
    if i < b.len() && b[i] == b'[' {
        while i < b.len() && b[i] != b']' {
            i += 1;
        }
        i += 1;
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
            i += 1;
        }
    }
    if i >= b.len() || b[i] != b'{' {
        return None;
    }
    let start = i + 1;
    let end = s[start..].find('}')? + start;
    Some((s[start..end].trim().to_string(), end + 1))
}

/// Files a LaTeX source includes, as written: (directory prefix for `\import`, name).
pub fn includes(src: &str) -> Vec<(String, String)> {
    let s = strip_comments(src);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = s[from..].find('\\').map(|p| p + from) {
        let rest = &s[pos + 1..];
        let name_len = rest.bytes().take_while(|c| c.is_ascii_alphabetic()).count();
        let cmd = &rest[..name_len];
        let after = pos + 1 + name_len;
        from = after.max(pos + 1);
        match cmd {
            "input" | "include" | "subfile" | "subfileinclude" => {
                if let Some((arg, end)) = brace_arg(&s, after) {
                    if !arg.is_empty() && !arg.contains('\\') {
                        out.push((String::new(), arg));
                    }
                    from = end;
                }
            }
            "import" | "subimport" | "inputfrom" | "includefrom" | "subinputfrom" | "subincludefrom" => {
                if let Some((dir, end)) = brace_arg(&s, after) {
                    if let Some((file, end2)) = brace_arg(&s, end) {
                        if !file.is_empty() && !file.contains('\\') {
                            out.push((dir, file));
                        }
                        from = end2;
                    } else {
                        from = end;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Join and normalize '/'-separated paths; None if it leaves the library.
fn join(base_dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = if rel.starts_with('/') { vec![] } else { base_dir.split('/').filter(|p| !p.is_empty()).collect() };
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

fn dir_of(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

fn with_tex(p: String) -> Vec<String> {
    if Path::new(&p).extension().is_some() {
        vec![p.clone(), format!("{p}.tex")]
    } else {
        vec![format!("{p}.tex")]
    }
}

/// Every `.tex` file of the library (hidden folders skipped): rel path -> text.
fn tex_files(library_root: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let walker = walkdir::WalkDir::new(library_root)
        .follow_links(false)
        .max_depth(MAX_DEPTH)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !(is_hidden(&e.file_name().to_string_lossy()) || e.file_name() == "node_modules"));
    for e in walker.filter_map(|e| e.ok()) {
        if out.len() >= MAX_FILES {
            break;
        }
        let p = e.path();
        if !e.file_type().is_file() || !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("tex")) {
            continue;
        }
        if e.metadata().map(|m| m.len() > MAX_BYTES).unwrap_or(true) {
            continue;
        }
        let Some(rel) = crate::state::to_rel(library_root, p) else { continue };
        if let Ok(text) = std::fs::read_to_string(p) {
            out.insert(rel, text);
        }
    }
    out
}

/// Files a main file reaches through its includes. TeX resolves names against the main
/// file's folder; the subfiles/import packages also resolve against the including file.
fn reached(files: &HashMap<String, String>, main: &str) -> HashSet<String> {
    let main_dir = dir_of(main).to_string();
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue = VecDeque::from([main.to_string()]);
    while let Some(f) = queue.pop_front() {
        if !seen.insert(f.clone()) || seen.len() > MAX_FILES {
            continue;
        }
        let Some(text) = files.get(&f) else { continue };
        let here = dir_of(&f).to_string();
        for (dir, name) in includes(text) {
            let rel = if dir.is_empty() { name } else { format!("{}/{name}", dir.trim_end_matches('/')) };
            for base in [&main_dir, &here] {
                for cand in join(base, &rel).map(with_tex).unwrap_or_default() {
                    if files.contains_key(&cand) && !seen.contains(&cand) {
                        queue.push_back(cand);
                    }
                }
            }
        }
    }
    seen
}

/// The main file for `rel` among `files`: a file with `\documentclass` that reaches it.
/// Closest folder wins (the same folder, then parents), then a file called `main.tex`.
pub fn find_root_in(files: &HashMap<String, String>, rel: &str) -> Option<String> {
    let mut best: Option<(usize, bool, usize, String)> = None;
    for (cand, text) in files {
        if cand == rel || !crate::latex::has_documentclass(text) {
            continue;
        }
        if !reached(files, cand).contains(rel) {
            continue;
        }
        // Distance: how many folders up from the edited file the main file sits (or far away).
        let cdir = dir_of(cand);
        let rdir = dir_of(rel);
        let dist = if rdir == cdir {
            0
        } else if cdir.is_empty() || rdir.starts_with(&format!("{cdir}/")) {
            rdir.split('/').count() - if cdir.is_empty() { 0 } else { cdir.split('/').count() }
        } else {
            100
        };
        let not_main = !cand.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case("main.tex"));
        let key = (dist, not_main, cand.len(), cand.clone());
        if best.as_ref().is_none_or(|b| key < *b) {
            best = Some(key);
        }
    }
    best.map(|b| b.3)
}

/// `find_root_in` over the `.tex` files of a folder (no cache).
pub fn find_root_in_dir(library_root: &Path, rel: &str) -> Option<String> {
    find_root_in(&tex_files(library_root), rel)
}

#[derive(Default)]
pub struct RootCache {
    map: Mutex<HashMap<(std::path::PathBuf, String), (Instant, Option<String>)>>,
}

impl RootCache {
    /// The main file of `rel` in the library at `library_root` (cached for a few seconds).
    pub fn find(&self, library_root: &Path, rel: &str) -> Option<String> {
        let key = (library_root.to_path_buf(), rel.to_string());
        if let Some((t, v)) = self.map.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            if t.elapsed() < CACHE_FOR {
                return v.clone();
            }
        }
        let found = find_root_in(&tex_files(library_root), rel);
        self.map.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (Instant::now(), found.clone()));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(files: &[(&str, &str)]) -> HashMap<String, String> {
        files.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect()
    }

    #[test]
    fn parses_include_commands() {
        let src = "\\input{intro}\n\\include{chapters/two} % \\input{commented}\n\\subfile{a/b.tex}\n\\import{parts/}{three}\n\\input{\\jobname-x}\n\\input {spaced}";
        let got = includes(src);
        assert_eq!(
            got,
            vec![
                (String::new(), "intro".into()),
                (String::new(), "chapters/two".into()),
                (String::new(), "a/b.tex".into()),
                ("parts/".into(), "three".into()),
                (String::new(), "spaced".into()),
            ]
        );
    }

    #[test]
    fn finds_main_through_nested_includes() {
        let files = lib(&[
            ("paper/main.tex", "\\documentclass{article}\\begin{document}\\input{sections/intro}\\end{document}"),
            ("paper/sections/intro.tex", "Intro \\input{sections/deep/detail}"),
            ("paper/sections/deep/detail.tex", "Detail"),
            ("other/main.tex", "\\documentclass{article}\\begin{document}x\\end{document}"),
            ("paper/sections/orphan.tex", "nobody includes me"),
        ]);
        assert_eq!(find_root_in(&files, "paper/sections/intro.tex").as_deref(), Some("paper/main.tex"));
        assert_eq!(find_root_in(&files, "paper/sections/deep/detail.tex").as_deref(), Some("paper/main.tex"));
        assert_eq!(find_root_in(&files, "paper/sections/orphan.tex"), None);
    }

    #[test]
    fn subfiles_and_import_resolve_relative_to_the_including_file() {
        let files = lib(&[
            ("thesis.tex", "\\documentclass{book}\\begin{document}\\subimport{ch1/}{ch1}\\end{document}"),
            ("ch1/ch1.tex", "\\import{figs/}{plot}"),
            ("ch1/figs/plot.tex", "plot"),
        ]);
        assert_eq!(find_root_in(&files, "ch1/figs/plot.tex").as_deref(), Some("thesis.tex"));
    }

    #[test]
    fn prefers_the_closest_main_file() {
        let files = lib(&[
            ("main.tex", "\\documentclass{article}\\input{paper/body}"),
            ("paper/draft.tex", "\\documentclass{article}\\input{body}"),
            ("paper/body.tex", "body"),
        ]);
        assert_eq!(find_root_in(&files, "paper/body.tex").as_deref(), Some("paper/draft.tex"));
    }

    #[test]
    fn join_stays_inside() {
        assert_eq!(join("a/b", "../c").as_deref(), Some("a/c"));
        assert_eq!(join("", "../x"), None);
    }
}
