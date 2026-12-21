//! Source control panel in the sidebar: git status of one library, stage/unstage, diffs,
//! commit, pull/push and the automatic pull/push switch (`src-tauri/src/git.rs`).

use leptos::prelude::*;
use leptos::task::spawn_local;
use notedeck_types::{GitFile, GitStatus};
use serde_json::json;
use wasm_bindgen::JsValue;

use crate::dialogs::{confirm_box, modal, toast, Btn, ModalSpec};
use crate::state::Current;
use crate::tauri::{invoke, invoke_unit, listen};
use crate::util::{esc, icon_view, toast_err};

fn letter_class(l: &str) -> &'static str {
    match l {
        "M" => "git-m",
        "A" | "?" => "git-a",
        "D" => "git-d",
        "R" | "C" => "git-r",
        "U" => "git-u",
        _ => "",
    }
}

fn diff_html(diff: &str) -> String {
    let mut out = String::from("<pre class=\"git-diff\">");
    for line in diff.lines() {
        let cls = if line.starts_with("+++") || line.starts_with("---") || line.starts_with("diff ") || line.starts_with("index ") {
            "meta"
        } else if line.starts_with('+') {
            "add"
        } else if line.starts_with('-') {
            "del"
        } else if line.starts_with("@@") {
            "hunk"
        } else {
            ""
        };
        out.push_str(&format!("<span class=\"{cls}\">{}</span>\n", esc(line)));
    }
    if diff.trim().is_empty() {
        out.push_str("No changes to show.");
    }
    out.push_str("</pre>");
    out
}

#[component]
pub fn GitPanel() -> impl IntoView {
    let store = crate::state::use_store();
    let collapsed = RwSignal::new(false);
    let picked = RwSignal::new(None::<u32>);
    let status = RwSignal::new(None::<GitStatus>);
    let busy = RwSignal::new(false);
    let message = RwSignal::new(String::new());
    let seq = StoredValue::new(0u64);

    // The library shown: the one picked here, else the open file's, else the first.
    let root = Memo::new(move |_| {
        let roots = store.config.with(|c| c.roots.iter().map(|r| r.id).collect::<Vec<_>>());
        if let Some(p) = picked.get().filter(|p| roots.contains(p)) {
            return Some(p);
        }
        let cur = store.current.with(|c| match c {
            Some(Current::Entry { root, .. }) => Some(*root),
            _ => None,
        });
        cur.or_else(|| roots.first().copied())
    });

    let refresh = move || {
        let Some(r) = root.get_untracked() else {
            status.set(None);
            return;
        };
        seq.update_value(|s| *s += 1);
        let my = seq.get_value();
        spawn_local(async move {
            let res = invoke::<_, GitStatus>("git_status", &json!({"root": r})).await;
            if seq.get_value() != my {
                return;
            }
            match res {
                Ok(s) => status.set(Some(s)),
                Err(e) => {
                    status.set(None);
                    store.status.set(format!("Git: {e}"));
                }
            }
        });
    };

    Effect::new(move |_| {
        root.track();
        refresh();
    });

    spawn_local(async move {
        let _ = listen("git-changed", move |p: JsValue| {
            if p.as_f64().map(|v| v as u32) == root.get_untracked() {
                refresh();
            }
        })
        .await;
        let _ = listen("library-changed", move |p: JsValue| {
            if p.as_f64().map(|v| v as u32) == root.get_untracked() {
                refresh();
            }
        })
        .await;
    });

    let run = move |label: &'static str, cmd: &'static str, args: serde_json::Value| {
        busy.set(true);
        spawn_local(async move {
            match invoke::<_, serde_json::Value>(cmd, &args).await {
                Ok(v) => {
                    if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
                        toast(format!("{label}: {s}"), "info");
                    }
                }
                Err(e) => toast_err(e),
            }
            busy.set(false);
            refresh();
        });
    };

    // The commit button and Ctrl+Enter. The typed message is kept unless the commit happens.
    let commit = move || {
        let Some(r) = root.get_untracked() else { return };
        let m = message.get_untracked();
        if busy.get_untracked() || m.trim().is_empty() {
            return;
        }
        let outside = status.with_untracked(|s| s.as_ref().map(|s| s.outside_staged.clone()).unwrap_or_default());
        busy.set(true);
        spawn_local(async move {
            let include = !outside.is_empty();
            // `confirm_box` escapes the message itself.
            let question = format!(
                "These files outside this library are staged and would be committed too: {}",
                outside.join(", ")
            );
            if include && !confirm_box("Commit files outside this library?", &question, "Commit them too", false).await {
                busy.set(false);
                return;
            }
            match invoke::<_, String>("git_commit", &json!({"root": r, "message": m.clone(), "includeOutside": include})).await {
                Ok(head) => {
                    if message.get_untracked() == m {
                        message.set(String::new());
                    }
                    toast(format!("Committed: {head}"), "info");
                }
                Err(e) => toast_err(e),
            }
            busy.set(false);
            refresh();
        });
    };

    let show_diff = move |f: GitFile, staged: bool| {
        let Some(r) = root.get_untracked() else { return };
        spawn_local(async move {
            match invoke::<_, String>("git_diff", &json!({"root": r, "path": f.path, "staged": staged})).await {
                Ok(d) => {
                    let mut spec = ModalSpec::new(&format!("{} {}", f.path, if staged { "(staged)" } else { "" }));
                    spec.message = diff_html(&d);
                    spec.buttons = vec![Btn::plain("Open file", "open"), Btn::primary("Close", "close")];
                    if let Some(res) = modal(spec).await {
                        if res.button == "open" {
                            store.open_entry(r, &f.path, None).await;
                        }
                    }
                }
                Err(e) => toast_err(e),
            }
        });
    };

    let file_row = move |f: GitFile, staged: bool| {
        let letter = if staged { f.index.clone() } else { f.worktree.clone() };
        let letter = if letter == "?" { "U".to_string() } else { letter };
        let untracked = f.worktree == "?";
        let name = f.path.rsplit('/').next().unwrap_or(&f.path).to_string();
        let dir = f.path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
        let (f1, f2, f3) = (f.clone(), f.clone(), f.clone());
        view! {
            <li class="git-file" title=f.path.clone()>
                <span class="git-name" on:click=move |_| show_diff(f1.clone(), staged)>
                    {name}" "<small class="muted">{dir}</small>
                </span>
                <span class="git-actions">
                    {(!staged && !untracked).then(|| view! {
                        <button class="icon-btn small" title="Discard changes" on:click=move |_| {
                            let f = f2.clone();
                            let Some(r) = root.get_untracked() else { return };
                            spawn_local(async move {
                                if confirm_box("Discard changes?", &format!("The unsaved-to-git changes to {} will be lost.", f.path), "Discard", true).await {
                                    run("Discard", "git_discard", json!({"root": r, "paths": [f.path]}));
                                }
                            });
                        }>"\u{21ba}"</button>
                    })}
                    <button class="icon-btn small" title=if staged { "Unstage" } else { "Stage" } on:click=move |_| {
                        let Some(r) = root.get_untracked() else { return };
                        let cmd = if staged { "git_unstage" } else { "git_stage" };
                        run("", cmd, json!({"root": r, "paths": [f3.path.clone()]}));
                    }>{if staged { "\u{2212}" } else { "+" }}</button>
                </span>
                <span class=format!("git-letter {}", letter_class(&letter))>{letter.clone()}</span>
            </li>
        }
    };

    let body = move || {
        let Some(r) = root.get() else {
            return view! { <p class="muted git-empty">"Open a library to use git."</p> }.into_any();
        };
        let Some(st) = status.get() else {
            return view! { <p class="muted git-empty">"Loading\u{2026}"</p> }.into_any();
        };
        if !st.is_repo {
            return view! {
                <div class="git-empty">
                    <p class="muted">"This library is not a git repository."</p>
                    <button class="btn small" on:click=move |_| run("Git", "git_init", json!({"root": r}))>"Initialize repository"</button>
                </div>
            }
            .into_any();
        }
        let staged: Vec<GitFile> = st.files.iter().filter(|f| f.index != " " && f.index != "?").cloned().collect();
        let unstaged: Vec<GitFile> = st.files.iter().filter(|f| f.worktree != " ").cloned().collect();
        let branch = st.branch.clone().unwrap_or_else(|| "(no branch)".into());
        let sync = match (&st.upstream, st.has_remote) {
            (Some(u), _) => format!("{u} \u{2191}{} \u{2193}{}", st.ahead, st.behind),
            (None, true) => "not pushed yet".into(),
            (None, false) => "no remote".into(),
        };
        let auto = st.auto_sync;
        let last = st.last_sync.clone().map(|m| (m, st.last_sync_ok));
        let n_outside = st.outside_staged.len();
        let n_staged = staged.len();
        let n_unstaged = unstaged.len();
        view! {
            <div class="git-head">
                <span class="git-branch" title=sync.clone()>{icon_view("git", "")}" "{branch}</span>
                <small class="muted">{sync}</small>
            </div>
            <div class="git-buttons">
                <button class="btn small" disabled=move || busy.get() on:click=move |_| run("Pull", "git_pull", json!({"root": r}))>"Pull"</button>
                <button class="btn small" disabled=move || busy.get() on:click=move |_| run("Push", "git_push", json!({"root": r}))>"Push"</button>
                <button class="icon-btn small" title="Refresh" on:click=move |_| refresh()>{icon_view("refresh", "")}</button>
            </div>
            <label class="git-auto" title="Fetch, pull and push on a timer. Changes are never committed for you.">
                <input type="checkbox" prop:checked=auto on:change=move |ev| {
                    let on = event_target_checked(&ev);
                    spawn_local(async move {
                        if let Err(e) = invoke_unit("git_set_auto", &json!({"root": r, "enabled": on})).await {
                            toast_err(e);
                        }
                        refresh();
                    });
                }/>
                " Auto pull & push"
            </label>
            {last.map(|(m, ok)| view! { <p class=if ok { "git-last muted" } else { "git-last git-err" }>{m}</p> })}
            <textarea class="git-msg" rows="2" placeholder="Commit message (Ctrl+Enter)"
                prop:value=move || message.get()
                on:input=move |ev| message.set(event_target_value(&ev))
                on:keydown=move |ev| {
                    if ev.key() == "Enter" && (ev.ctrl_key() || ev.meta_key()) {
                        ev.prevent_default();
                        commit();
                    }
                }></textarea>
            <button class="btn small primary git-commit" disabled=move || busy.get() || message.with(|m| m.trim().is_empty())
                title="Commits the staged files, or every change when nothing is staged"
                on:click=move |_| commit()>{if n_staged > 0 { format!("Commit {n_staged} staged") } else { "Commit all".to_string() }}</button>
            {(n_outside > 0).then(|| view! {
                <p class="git-last muted">
                    {format!("Also staged outside this library: {n_outside} file{}", if n_outside == 1 { "" } else { "s" })}
                </p>
            })}
            {(n_staged > 0).then(|| view! {
                <h4 class="git-sub">"Staged "<small>{n_staged}</small>
                    <button class="icon-btn small" title="Unstage all" on:click=move |_| run("", "git_unstage", json!({"root": r, "paths": []}))>"\u{2212}"</button>
                </h4>
                <ul class="git-files">{staged.into_iter().map(|f| file_row(f, true)).collect_view()}</ul>
            })}
            <h4 class="git-sub">"Changes "<small>{n_unstaged}</small>
                {(n_unstaged > 0).then(|| view! {
                    <button class="icon-btn small" title="Stage all" on:click=move |_| run("", "git_stage", json!({"root": r, "paths": []}))>"+"</button>
                })}
            </h4>
            <ul class="git-files">{unstaged.into_iter().map(|f| file_row(f, false)).collect_view()}</ul>
        }
        .into_any()
    };

    let roots = Memo::new(move |_| store.config.with(|c| c.roots.clone()));
    view! {
        <section class="side-section git-panel" id="sec-git" class:collapsed=move || collapsed.get() hidden=move || roots.with(|r| r.is_empty())>
            <h3 data-collapse on:click=move |ev| {
                let e: web_sys::Event = ev.into();
                if crate::util::closest(&e, "select").is_none() {
                    collapsed.update(|c| *c = !*c);
                }
            }>"Source control"
                <select class="git-root" title="Library"
                    on:change=move |ev| picked.set(event_target_value(&ev).parse().ok())
                    prop:value=move || root.get().map(|r| r.to_string()).unwrap_or_default()>
                    {move || roots.get().into_iter().map(|r| view! { <option value=r.id.to_string()>{r.name.clone()}</option> }).collect_view()}
                </select>
            </h3>
            <div class="git-body">{body}</div>
        </section>
    }
}
