//! Search palette (port of the search section of `ui/app.js`): Ctrl+K / Ctrl+P, unified Rust
//! `search` command, recent list when the query is empty, stale-result guard.

use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::JsCast;

use crate::state::{use_store, SearchRow, Store};
use notedeck_types::SearchResult;
use crate::tauri::invoke;
use crate::util::{by_id, kind_icon_static, parent_path, query, sleep, spawn, timeout};

const SEARCH_CHIPS: &[&str] = &["ext:pdf", "ext:md", "ext:tex", "ext:xlsx", "in:note"];

fn has_chip_token(q: &str, token: &str) -> bool {
    let tok = token.to_ascii_lowercase();
    q.split_whitespace().any(|t| t.to_ascii_lowercase() == tok)
}

fn toggle_chip_token(q: &str, token: &str) -> String {
    let tok = token.to_ascii_lowercase();
    let mut parts: Vec<&str> = q.split_whitespace().collect();
    if let Some(pos) = parts.iter().position(|t| t.to_ascii_lowercase() == tok) {
        parts.remove(pos);
    } else {
        parts.insert(0, token);
    }
    let out = parts.join(" ");
    if out.is_empty() { out } else { format!("{out} ") }
}

fn input_el() -> Option<web_sys::HtmlInputElement> {
    by_id("search-input").and_then(|e| e.dyn_into().ok())
}

impl Store {
    pub fn open_search(self) {
        self.search_open.set(true);
        timeout(0, move || {
            if let Some(i) = input_el() {
                i.select();
                let _ = i.focus();
            }
        });
        self.run_search();
    }

    pub fn close_search(self) {
        if self.search_open.get_untracked() {
            self.search_open.set(false);
        }
    }

    /// Debounced (120 ms) search of the current input value.
    pub fn run_search(self) {
        self.search_timer.with_value(|t| {
            t.set(120, move || spawn(async move { self.search_now().await }))
        });
    }

    async fn search_now(self) {
        let q = self.search_query.get_untracked().trim().to_string();
        let rows: Vec<SearchRow> = if q.is_empty() {
            self.overview
                .with_untracked(|o| o.recent.clone())
                .into_iter()
                .map(|e| SearchRow {
                    root: e.root,
                    path: e.path,
                    name: e.name,
                    is_dir: e.kind == "folder",
                    kind: e.kind,
                    snippet: None,
                    source: String::new(),
                    section: "Recent",
                    match_kind: String::new(),
                    page: None,
                    sheet: None,
                    line: None,
                })
                .collect()
        } else {
            // One ranked list from Rust: name matches, then content and companion-note hits.
            let hits = invoke::<_, Vec<SearchResult>>("search", &json!({"query": q})).await.unwrap_or_default();
            if self.search_query.get_untracked().trim() != q {
                return; // a newer query is on its way
            }
            hits.into_iter()
                .map(|h| SearchRow {
                    section: if h.match_kind == "annotation" {
                        "PDF Highlights"
                    } else {
                        match h.source.as_str() {
                            "name" => "Files & folders",
                            "note" => "Companion notes",
                            _ => "In notes",
                        }
                    },
                    root: h.root,
                    path: h.path,
                    name: h.name,
                    kind: h.kind,
                    is_dir: h.is_dir,
                    snippet: h.snippet,
                    source: h.source,
                    match_kind: h.match_kind,
                    page: h.page,
                    sheet: h.sheet,
                    line: h.line,
                })
                .collect()
        };
        self.search_sel.set(0);
        self.search_results.set(rows);
    }

    pub fn pick_search(self, i: usize) {
        let Some(r) = self.search_results.with_untracked(|v| v.get(i).cloned()) else { return };
        self.close_search();
        self.reveal_in_tree(r.root, &r.path);
        let target_jump = r.page.or(r.line).filter(|&n| n > 0).map(|n| n as u32);
        let open_notes = r.source == "note" || r.match_kind == "annotation";
        spawn(async move {
            self.open_entry(r.root, &r.path, None).await;
            if open_notes {
                self.toggle_notes(Some(true));
            }
            if let Some(pos) = target_jump {
                for _ in 0..80 {
                    if let Some(go) = self.viewer.get_value().and_then(|v| v.goto_line) {
                        go(pos);
                        break;
                    }
                    sleep(50).await;
                }
            }
        });
    }
}

#[component]
pub fn SearchOverlay() -> impl IntoView {
    let store = use_store();
    let on_key = move |ev: web_sys::KeyboardEvent| {
        let n = store.search_results.with_untracked(|r| r.len());
        match ev.key().as_str() {
            "ArrowDown" | "ArrowUp" => {
                ev.prevent_default();
                let d: i64 = if ev.key() == "ArrowDown" { 1 } else { -1 };
                let cur = store.search_sel.get_untracked() as i64;
                store.search_sel.set(((cur + d + n as i64) % (n.max(1) as i64)) as usize);
                timeout(0, || {
                    if let Some(el) = query(".sr.sel") {
                        crate::util::scroll_nearest(&el);
                    }
                });
            }
            "Enter" => {
                ev.prevent_default();
                store.pick_search(store.search_sel.get_untracked());
            }
            "Escape" => store.close_search(),
            _ => {}
        }
    };
    let list = move || {
        let rows = store.search_results.get();
        if rows.is_empty() {
            let msg = if store.search_query.with(|q| q.trim().is_empty()) {
                "Type to search names, note contents, and companion notes."
            } else {
                "No results."
            };
            return view! { <div class="sr-empty">{msg}</div> }.into_any();
        }
        let mut last = "";
        let mut out = Vec::new();
        for (i, r) in rows.iter().enumerate() {
            if r.section != last {
                out.push(view! { <div class="sr-section">{r.section}</div> }.into_any());
                last = r.section;
            }
            let path = if r.path.contains('/') { format!("{} / {}", store.root_name(r.root), parent_path(&r.path)) } else { store.root_name(r.root) };
            let badge = if r.match_kind == "annotation" {
                let lbl = r.page.map(|p| format!("highlight p. {p}")).unwrap_or_else(|| "highlight".into());
                Some(view! { <span class="sr-badge search-match-badge">{lbl}</span> })
            } else if r.source == "note" || r.match_kind == "note" {
                Some(view! { <span class="sr-badge search-match-badge">{"note".to_string()}</span> })
            } else if let Some(sh) = r.sheet.as_ref().filter(|s| !s.is_empty()) {
                Some(view! { <span class="sr-badge search-match-badge">{format!("sheet {sh}")}</span> })
            } else {
                None
            };
            let snip = r.snippet.clone().filter(|s| !s.is_empty()).map(|s| view! { <div class="sr-snip" inner_html=s></div> });
            out.push(
                view! {
                    <div class="sr" class:sel=move || store.search_sel.get() == i data-i=i>
                        {kind_icon_static(&r.kind)}
                        <div class="sr-body">
                            <div class="sr-name">{r.name.clone()}{badge}<span class="sr-path">{path}</span></div>
                            {snip}
                        </div>
                    </div>
                }
                .into_any(),
            );
        }
        out.collect_view().into_any()
    };
    view! {
        <div id="search-overlay" class:open=move || store.search_open.get()
            on:mousedown=move |ev: web_sys::MouseEvent| { if ev.target() == ev.current_target() { store.close_search(); } }>
            <div class="search-panel">
                <div class="search-head">
                    <svg class="ic" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" inner_html=r##"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>"##></svg>
                    <input id="search-input" placeholder="Search names and text" spellcheck="false" autocomplete="off"
                        prop:value=move || store.search_query.get()
                        on:input=move |ev| { store.search_query.set(event_target_value(&ev)); store.run_search(); }
                        on:keydown=on_key/>
                    <kbd>"Esc"</kbd>
                </div>
                <div class="search-chips" role="group" aria-label="Search filters">
                    {SEARCH_CHIPS.iter().map(|&tok| {
                        view! {
                            <button
                                class="search-chip"
                                class:active=move || has_chip_token(&store.search_query.get(), tok)
                                on:click=move |_| {
                                    let cur = store.search_query.get_untracked();
                                    store.search_query.set(toggle_chip_token(&cur, tok));
                                    store.run_search();
                                    if let Some(el) = input_el() {
                                        let _ = el.focus();
                                    }
                                }
                            >{tok}</button>
                        }
                    }).collect_view()}
                </div>
                <div id="search-results" on:click=move |ev: web_sys::MouseEvent| {
                    let e: web_sys::Event = ev.into();
                    if let Some(r) = crate::util::closest(&e, ".sr") {
                        if let Ok(i) = crate::util::attr(&r, "data-i").parse::<usize>() { store.pick_search(i); }
                    }
                }>{list}</div>
            </div>
        </div>
    }
}
