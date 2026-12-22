//! Git source control for a library: status, diffs, stage/unstage, commit, pull and push,
//! plus optional automatic pull/push on a timer (never automatic commits).
//!
//! It runs the installed `git`, so the user's config, credentials and SSH keys apply. For SSH
//! libraries git runs on the server (`ssh host 'cd <folder> && git …'`); commits made there
//! carry the local git identity, so co-authors sharing a server account stay distinct.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, State};

use crate::remote::shell_quote;
use crate::state::{AppState, Loc};
use notedeck_types::{GitFile, GitStatus};

type R<T> = Result<T, String>;

/// Shortest allowed auto-sync interval.
const MIN_INTERVAL: u32 = 15;
const MAX_DIFF: usize = 400_000;
/// NoteDeck's search index inside a library: rebuilt on demand and changed all the time, so
/// it is not offered for commits, and "all changes" leaves it out.
const SEARCH_INDEX: &str = ".notedeck/index.db";
const NOT_SEARCH_INDEX: &str = ":(exclude).notedeck/index.db*";

#[derive(Default)]
pub struct GitSync {
    /// One git operation at a time per library.
    locks: Mutex<HashMap<u32, Arc<Mutex<()>>>>,
    /// Outcome of the last automatic sync per library: (ok, message, unix time).
    last: Mutex<HashMap<u32, (bool, String, i64)>>,
}

impl GitSync {
    fn lock_for(&self, root: u32) -> Arc<Mutex<()>> {
        self.locks.lock().unwrap_or_else(|e| e.into_inner()).entry(root).or_default().clone()
    }
}

pub struct Out {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

fn local_git(dir: &PathBuf, args: &[String]) -> R<Out> {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir).args(args);
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    cmd.env("LC_ALL", "C");
    crate::sftp::hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| format!("Cannot run git ({e}). Is git installed?"))?;
    Ok(Out {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

fn remote_git(lib: &crate::remote::RemoteLib, args: &[String]) -> R<Out> {
    let base = lib.base()?;
    let quoted: Vec<String> = args.iter().map(|a| shell_quote(a)).collect();
    let script = format!(
        "cd {} && GIT_TERMINAL_PROMPT=0 GIT_SSH_COMMAND='ssh -o BatchMode=yes' LC_ALL=C git {}",
        shell_quote(&base),
        quoted.join(" ")
    );
    let mut cmd = lib.target.command();
    cmd.arg(&lib.target.dest).arg(script);
    let out = cmd.output().map_err(|e| format!("Cannot run ssh: {e}"))?;
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if out.status.code() == Some(255) && stderr.contains("ssh") {
        return Err(crate::sftp::explain_ssh_error(&stderr));
    }
    Ok(Out { ok: out.status.success(), stdout: String::from_utf8_lossy(&out.stdout).into_owned(), stderr })
}

/// Run git in the library folder (here or on the server).
pub fn run(loc: &Loc, args: &[&str]) -> R<Out> {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    match loc {
        Loc::Local(dir) => local_git(dir, &args),
        Loc::Remote(lib) => remote_git(lib, &args),
    }
}

fn run_ok(loc: &Loc, args: &[&str]) -> R<String> {
    let out = run(loc, args)?;
    if out.ok {
        Ok(out.stdout)
    } else {
        let msg = out.stderr.trim();
        Err(if msg.is_empty() { format!("git {} failed", args.first().unwrap_or(&"")) } else { msg.to_string() })
    }
}

/// `-c user.name=… -c user.email=…` from the local git config, so commits made on a server
/// are signed with your own name.
fn identity_args(app: &AppHandle, loc: &Loc) -> Vec<String> {
    // Local repositories: let git pick the identity (repo config, includeIf rules, ...).
    if matches!(loc, Loc::Local(_)) {
        return Vec::new();
    }
    let id = crate::collab::identity(&app.state::<crate::collab::Collab>());
    let mut v = Vec::new();
    if !id.name.is_empty() {
        v.push("-c".into());
        v.push(format!("user.name={}", id.name));
    }
    if !id.email.is_empty() {
        v.push("-c".into());
        v.push(format!("user.email={}", id.email));
    }
    v
}

/// Parse `git status --porcelain=v1 -z -b` (paths relative to the library folder: callers
/// pass `--relative`-style paths via the `prefix` that `rev-parse --show-prefix` gave).
pub fn parse_status(raw: &str, prefix: &str) -> (Option<String>, Option<String>, u32, u32, Vec<GitFile>) {
    let mut branch = None;
    let mut upstream = None;
    let (mut ahead, mut behind) = (0, 0);
    let mut files = Vec::new();
    let mut parts = raw.split('\0').filter(|s| !s.is_empty());
    while let Some(entry) = parts.next() {
        if let Some(head) = entry.strip_prefix("## ") {
            // "main...origin/main [ahead 1, behind 2]" | "No commits yet on main" | "HEAD (no branch)"
            let (names, counts) = match head.find(" [") {
                Some(i) => (&head[..i], &head[i + 2..head.len().saturating_sub(1)]),
                None => (head, ""),
            };
            let names = names.strip_prefix("No commits yet on ").unwrap_or(names);
            match names.split_once("...") {
                Some((b, u)) => {
                    branch = Some(b.to_string());
                    upstream = Some(u.to_string());
                }
                None => branch = Some(names.to_string()),
            }
            for c in counts.split(", ") {
                if let Some(n) = c.strip_prefix("ahead ") {
                    ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = c.strip_prefix("behind ") {
                    behind = n.parse().unwrap_or(0);
                }
            }
            continue;
        }
        if entry.len() < 4 {
            continue;
        }
        let x = entry[..1].to_string();
        let y = entry[1..2].to_string();
        let path = &entry[3..];
        let orig = if x == "R" || x == "C" { parts.next().map(|s| s.to_string()) } else { None };
        let Some(rel) = path.strip_prefix(prefix) else { continue };
        files.push(GitFile {
            path: rel.to_string(),
            index: x,
            worktree: y,
            orig: orig.and_then(|o| o.strip_prefix(prefix).map(str::to_string)),
        });
    }
    (branch, upstream, ahead, behind, files)
}

fn status_of(app: &AppHandle, root: u32, loc: &Loc) -> R<GitStatus> {
    let inside = run(loc, &["rev-parse", "--is-inside-work-tree"])?;
    let auto = app.state::<AppState>().config.lock().unwrap_or_else(|e| e.into_inner()).git_auto_sync.contains(&root);
    let last = app.state::<GitSync>().last.lock().unwrap_or_else(|e| e.into_inner()).get(&root).cloned();
    let mut st = GitStatus {
        auto_sync: auto,
        last_sync: last.as_ref().map(|l| l.1.clone()),
        last_sync_ok: last.as_ref().map(|l| l.0).unwrap_or(true),
        last_sync_at: last.as_ref().map(|l| l.2).unwrap_or(0),
        ..Default::default()
    };
    if !inside.ok || inside.stdout.trim() != "true" {
        return Ok(st);
    }
    st.is_repo = true;
    let prefix = run_ok(loc, &["rev-parse", "--show-prefix"])?.trim().to_string();
    let raw = run_ok(loc, &["status", "--porcelain=v1", "-z", "-b", "--untracked-files=all", "--", "."])?;
    let (branch, upstream, ahead, behind, files) = parse_status(&raw, &prefix);
    st.branch = branch;
    st.upstream = upstream;
    st.ahead = ahead;
    st.behind = behind;
    st.files = files.into_iter().filter(|f| !(f.worktree == "?" && f.path.starts_with(SEARCH_INDEX))).collect();
    st.has_remote = !run_ok(loc, &["remote"]).unwrap_or_default().trim().is_empty();
    Ok(st)
}

async fn with_loc<T: Send + 'static>(app: AppHandle, root: u32, f: impl FnOnce(&AppHandle, &Loc) -> R<T> + Send + 'static) -> R<T> {
    tauri::async_runtime::spawn_blocking(move || {
        let loc = app.state::<AppState>().loc(root)?;
        let lock = app.state::<GitSync>().lock_for(root);
        let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
        f(&app, &loc)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn changed(app: &AppHandle, root: u32) {
    let _ = app.emit("git-changed", root);
}

fn check_paths(paths: &[String]) -> R<()> {
    for p in paths {
        crate::remote::rel_parts(p)?;
        if p.starts_with('-') {
            return Err("Invalid path".into());
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn git_status(app: AppHandle, root: u32) -> R<GitStatus> {
    with_loc(app, root, move |app, loc| status_of(app, root, loc)).await
}

/// Diff of one file: staged (`index`) or unstaged changes; untracked files show as all new.
#[tauri::command]
pub async fn git_diff(app: AppHandle, root: u32, path: String, staged: bool) -> R<String> {
    check_paths(std::slice::from_ref(&path))?;
    with_loc(app, root, move |_, loc| {
        let mut out = if staged {
            run_ok(loc, &["diff", "--no-color", "--cached", "--", &path])?
        } else {
            run_ok(loc, &["diff", "--no-color", "--", &path])?
        };
        if out.trim().is_empty() && !staged {
            let untracked = run_ok(loc, &["ls-files", "--others", "--exclude-standard", "--", &path])?;
            if !untracked.trim().is_empty() {
                // Exit code 1 means "differences found" here.
                out = run(loc, &["diff", "--no-color", "--no-index", "--", "/dev/null", &path])?.stdout;
            }
        }
        if out.len() > MAX_DIFF {
            let mut cut = MAX_DIFF;
            while !out.is_char_boundary(cut) {
                cut -= 1;
            }
            out.truncate(cut);
            out.push_str("\n… (diff truncated)\n");
        }
        Ok(out)
    })
    .await
}

#[tauri::command]
pub async fn git_stage(app: AppHandle, root: u32, paths: Vec<String>) -> R<()> {
    check_paths(&paths)?;
    with_loc(app, root, move |app, loc| {
        let mut args = vec!["add", "-A", "--"];
        let all = [".", NOT_SEARCH_INDEX];
        args.extend(if paths.is_empty() { all.iter().map(|s| *s).collect::<Vec<_>>() } else { paths.iter().map(|s| s.as_str()).collect() });
        run_ok(loc, &args)?;
        changed(app, root);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn git_unstage(app: AppHandle, root: u32, paths: Vec<String>) -> R<()> {
    check_paths(&paths)?;
    with_loc(app, root, move |app, loc| {
        let mut args = vec!["restore", "--staged", "--"];
        if paths.is_empty() {
            args.push(".");
        }
        args.extend(paths.iter().map(|s| s.as_str()));
        if run_ok(loc, &args).is_err() {
            // No commit yet: there is no HEAD to restore from.
            let mut a = vec!["rm", "--cached", "-r", "-q", "--"];
            a.extend(paths.iter().map(|s| s.as_str()));
            run_ok(loc, &a)?;
        }
        changed(app, root);
        Ok(())
    })
    .await
}

/// Throw away unstaged changes of tracked files (untracked files are left alone).
#[tauri::command]
pub async fn git_discard(app: AppHandle, root: u32, paths: Vec<String>) -> R<()> {
    check_paths(&paths)?;
    if paths.is_empty() {
        return Err("Choose the files to discard".into());
    }
    with_loc(app, root, move |app, loc| {
        let mut args = vec!["restore", "--"];
        args.extend(paths.iter().map(|s| s.as_str()));
        run_ok(loc, &args)?;
        changed(app, root);
        Ok(())
    })
    .await
}

/// Commit what is staged; with nothing staged, commit every change (like most editors).
#[tauri::command]
pub async fn git_commit(app: AppHandle, root: u32, message: String) -> R<String> {
    let message = message.trim().to_string();
    if message.is_empty() {
        return Err("Write a commit message".into());
    }
    with_loc(app, root, move |app, loc| {
        let staged = run(loc, &["diff", "--cached", "--quiet"])?;
        if staged.ok {
            run_ok(loc, &["add", "-A", "--", ".", NOT_SEARCH_INDEX])?;
        }
        let mut args = identity_args(app, loc);
        args.extend(["commit".to_string(), "-q".into(), "-m".into(), message.clone()]);
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        run_ok(loc, &refs)?;
        let head = run_ok(loc, &["log", "-1", "--format=%h %s"]).unwrap_or_default();
        changed(app, root);
        Ok(head.trim().to_string())
    })
    .await
}

fn pull(app: &AppHandle, loc: &Loc) -> R<String> {
    let mut args = identity_args(app, loc);
    args.extend(["pull", "--rebase", "--autostash", "--no-edit"].map(String::from));
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = run(loc, &refs)?;
    if out.ok {
        return Ok(first_line(&out.stdout, "Up to date"));
    }
    // Leave the folder as it was rather than half rebased.
    let _ = run(loc, &["rebase", "--abort"]);
    Err(format!("Pull failed (your files are unchanged): {}", last_lines(&out.stderr)))
}

fn push(loc: &Loc, has_upstream: bool) -> R<String> {
    let out = if has_upstream { run(loc, &["push"])? } else { run(loc, &["push", "-u", "origin", "HEAD"])? };
    if out.ok {
        Ok(first_line(&out.stderr, "Pushed"))
    } else {
        Err(format!("Push failed: {}", last_lines(&out.stderr)))
    }
}

fn first_line(s: &str, fallback: &str) -> String {
    s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(fallback).to_string()
}

fn last_lines(s: &str) -> String {
    let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("hint:")).collect();
    let n = lines.len();
    lines[n.saturating_sub(3)..].join(" ")
}

#[tauri::command]
pub async fn git_pull(app: AppHandle, root: u32) -> R<String> {
    with_loc(app, root, move |app, loc| {
        let r = pull(app, loc);
        changed(app, root);
        let _ = app.emit("library-changed", root);
        r
    })
    .await
}

#[tauri::command]
pub async fn git_push(app: AppHandle, root: u32) -> R<String> {
    with_loc(app, root, move |app, loc| {
        let st = status_of(app, root, loc)?;
        let r = push(loc, st.upstream.is_some());
        changed(app, root);
        r
    })
    .await
}

#[tauri::command]
pub async fn git_init(app: AppHandle, root: u32) -> R<()> {
    with_loc(app, root, move |app, loc| {
        run_ok(loc, &["init", "-q"])?;
        changed(app, root);
        Ok(())
    })
    .await
}

/// Turn automatic pull/push on or off for a library, and set the interval (seconds, all libraries).
#[tauri::command]
pub fn git_set_auto(app: AppHandle, state: State<AppState>, root: u32, enabled: bool, interval: Option<u32>) -> R<()> {
    {
        let mut c = state.config.lock().unwrap_or_else(|e| e.into_inner());
        c.git_auto_sync.retain(|r| *r != root);
        if enabled {
            c.git_auto_sync.push(root);
        }
        if let Some(i) = interval {
            c.git_sync_interval = i.clamp(MIN_INTERVAL, 24 * 3600);
        }
    }
    state.save_config()?;
    changed(&app, root);
    Ok(())
}

/// One automatic sync: fetch, then pull if behind (rebasing local commits if both sides
/// moved) and push if ahead. Uncommitted edits are kept (autostash) and never committed.
fn auto_sync_once(app: &AppHandle, root: u32) -> R<Option<String>> {
    let loc = app.state::<AppState>().loc(root)?;
    let lock = app.state::<GitSync>().lock_for(root);
    let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
    let st = status_of(app, root, &loc)?;
    if !st.is_repo || !st.has_remote || st.upstream.is_none() {
        return Ok(None);
    }
    if st.files.iter().any(|f| f.index == "U" || f.worktree == "U") {
        return Err("Resolve the merge conflicts first".into());
    }
    let fetch = run(&loc, &["fetch", "--quiet"])?;
    if !fetch.ok {
        return Err(format!("Fetch failed: {}", last_lines(&fetch.stderr)));
    }
    let st = status_of(app, root, &loc)?;
    let mut did = Vec::new();
    if st.behind > 0 {
        pull(app, &loc)?;
        did.push(format!("pulled {} commit{}", st.behind, if st.behind == 1 { "" } else { "s" }));
        let _ = app.emit("library-changed", root);
    }
    let st = status_of(app, root, &loc)?;
    if st.ahead > 0 && st.behind == 0 {
        push(&loc, true)?;
        did.push(format!("pushed {} commit{}", st.ahead, if st.ahead == 1 { "" } else { "s" }));
    }
    Ok((!did.is_empty()).then(|| did.join(", ")))
}

pub fn start_auto_sync(app: AppHandle) {
    std::thread::spawn(move || {
        let mut next: HashMap<u32, Instant> = HashMap::new();
        loop {
            std::thread::sleep(Duration::from_secs(3));
            let (roots, interval) = {
                let st = app.state::<AppState>();
                let c = st.config.lock().unwrap_or_else(|e| e.into_inner());
                (c.git_auto_sync.clone(), c.git_sync_interval.max(MIN_INTERVAL))
            };
            next.retain(|r, _| roots.contains(r));
            for root in roots {
                let due = next.get(&root).is_none_or(|t| Instant::now() >= *t);
                if !due {
                    continue;
                }
                next.insert(root, Instant::now() + Duration::from_secs(interval as u64));
                let result = auto_sync_once(&app, root);
                let now = crate::db::now();
                let entry = match result {
                    Ok(Some(msg)) => Some((true, msg, now)),
                    Ok(None) => None,
                    Err(e) => Some((false, e, now)),
                };
                if let Some(entry) = entry {
                    app.state::<GitSync>().last.lock().unwrap_or_else(|e| e.into_inner()).insert(root, entry);
                }
                changed(&app, root);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_status() {
        let raw = "## main...origin/main [ahead 2, behind 1]\0 M notes/a.md\0A  new.md\0?? draft.tex\0R  b.md\0old b.md\0";
        let (branch, up, ahead, behind, files) = parse_status(raw, "");
        assert_eq!(branch.as_deref(), Some("main"));
        assert_eq!(up.as_deref(), Some("origin/main"));
        assert_eq!((ahead, behind), (2, 1));
        let got: Vec<(&str, &str, &str)> = files.iter().map(|f| (f.path.as_str(), f.index.as_str(), f.worktree.as_str())).collect();
        assert_eq!(got, [("notes/a.md", " ", "M"), ("new.md", "A", " "), ("draft.tex", "?", "?"), ("b.md", "R", " ")]);
        assert_eq!(files[3].orig.as_deref(), Some("old b.md"));
    }

    #[test]
    fn parses_new_repo_and_strips_prefix() {
        let (branch, up, a, b, files) = parse_status("## No commits yet on main\0?? lib/x.md\0?? other/y.md\0", "lib/");
        assert_eq!(branch.as_deref(), Some("main"));
        assert!(up.is_none());
        assert_eq!((a, b), (0, 0));
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "x.md");
    }

    #[test]
    fn rejects_option_like_paths() {
        assert!(check_paths(&["-rf".into()]).is_err());
        assert!(check_paths(&["../x".into()]).is_err());
        assert!(check_paths(&["a/b.md".into()]).is_ok());
    }

    #[test]
    fn staging_everything_leaves_the_search_index_out() {
        let dir = std::env::temp_dir().join(format!("nd-git-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("lib/.notedeck/sidecars")).unwrap();
        for f in ["a.md", ".notedeck/index.db", ".notedeck/index.db-wal", ".notedeck/sidecars/a.md.notes.md"] {
            std::fs::write(dir.join("lib").join(f), "x").unwrap();
        }
        // The library may be a folder inside the repository.
        let loc = Loc::Local(dir.join("lib"));
        if !run(&Loc::Local(dir.clone()), &["init", "-q"]).is_ok_and(|o| o.ok) {
            return; // no git here
        }
        run_ok(&loc, &["add", "-A", "--", ".", NOT_SEARCH_INDEX]).unwrap();
        let staged = run_ok(&loc, &["ls-files"]).unwrap();
        assert_eq!(staged.lines().collect::<Vec<_>>(), [".notedeck/sidecars/a.md.notes.md", "a.md"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
