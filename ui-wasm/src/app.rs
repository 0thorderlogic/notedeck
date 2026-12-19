//! Shell layout. Element ids and classes match `ui/index.html` so `ui/app.css` applies as is.

use leptos::prelude::*;
use leptos::task::spawn_local;
use notedeck_types::{Config, Node};
use serde::Serialize;

use crate::sidebar::Trees;
use crate::state::{use_store, Current, Store};
use crate::tauri::{invoke, NoArgs};
use crate::util::{base_name, icon};
use crate::viewers::{Viewer, ViewerCtx};

#[derive(Serialize)]
struct RootArg {
    root: u32,
}

/// Load config and every library tree (port of `refreshAll`).
pub async fn refresh_all(store: Store) {
    match invoke::<_, Config>("get_config", &NoArgs {}).await {
        Ok(cfg) => {
            apply_theme(&cfg);
            let ids: Vec<u32> = cfg.roots.iter().map(|r| r.id).collect();
            store.config.set(cfg);
            for id in ids {
                let nodes = invoke::<_, Vec<Node>>("list_tree", &RootArg { root: id }).await.unwrap_or_default();
                store.trees.update(|t| {
                    t.insert(id, nodes);
                });
            }
        }
        Err(e) => store.status.set(format!("Cannot load settings: {e}")),
    }
}

/// Light/dark from the config (custom themes: their base only, until stage 3 ports the rest).
fn apply_theme(cfg: &Config) {
    let custom_base = cfg.theme.strip_prefix("custom:").and_then(|id| {
        cfg.custom_themes
            .iter()
            .find(|t| t.get("id").and_then(|v| v.as_str()) == Some(id))
            .and_then(|t| t.get("base").and_then(|v| v.as_str()).map(str::to_string))
    });
    let dark_sys = web_sys::window()
        .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
        .is_some_and(|m| m.matches());
    let pick = custom_base.unwrap_or_else(|| match cfg.theme.as_str() {
        "light" | "dark" => cfg.theme.clone(),
        _ => if dark_sys { "dark".into() } else { "light".into() },
    });
    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()) {
        let _ = el.set_attribute("data-theme", if pick == "dark" { "dark" } else { "light" });
    }
}

#[component]
pub fn App() -> impl IntoView {
    let store = Store::new();
    provide_context(store);
    #[cfg(debug_assertions)]
    crate::debug::install(store);
    spawn_local(refresh_all(store));

    view! {
        <div id="app">
            <aside id="sidebar">
                <div class="side-head">
                    <div class="brand"><img src="icon.png" alt=""/><span>"NoteDeck"</span></div>
                </div>
                <div id="side-scroll">
                    <section class="side-section" id="sec-libs">
                        <h3>"Libraries"</h3>
                        <div id="trees"><Trees/></div>
                    </section>
                </div>
            </aside>
            <div id="resizer"></div>
            <main id="main">
                <header id="toolbar"><Breadcrumb/></header>
                <div id="viewer-wrap">
                    <div id="viewer" class="viewer"><Main/></div>
                </div>
                <footer id="statusbar">
                    <span class="status-left"><span class="status-text">{move || store.status.get()}</span></span>
                </footer>
            </main>
        </div>
    }
}

#[component]
fn Breadcrumb() -> impl IntoView {
    let store = use_store();
    move || {
        let label = match store.current.get() {
            Some(Current::Entry { path, .. }) if !path.is_empty() => base_name(&path).to_string(),
            Some(Current::Tag(t)) => format!("#{t}"),
            _ => "NoteDeck".to_string(),
        };
        view! { <nav class="breadcrumb"><span class="crumb current">{label}</span></nav> }
    }
}

#[component]
fn Main() -> impl IntoView {
    let store = use_store();
    move || match store.current.get() {
        Some(Current::Entry { root, path, kind, is_dir: false }) => {
            let _remount_on_mode_change = store.edit.get();
            store.viewer.set_value(None);
            // Minimal wiring; the shell stage connects find bar, outline, word count and dirty state.
            let ctx = ViewerCtx {
                root,
                path,
                kind,
                edit: store.edit.get_untracked(),
                theme: Signal::derive(|| {
                    web_sys::window()
                        .and_then(|w| w.document())
                        .and_then(|d| d.document_element())
                        .and_then(|e| e.get_attribute("data-theme"))
                        .unwrap_or_else(|| "light".into())
                }),
                preview_vars: Signal::derive(|| None),
                has_libreoffice: false,
                autosave: store.config.with_untracked(|c| c.autosave),
                register: std::rc::Rc::new(move |api| store.viewer.set_value(Some(api))),
                on_dirty: std::rc::Rc::new(move |d| store.dirty.set(d)),
                on_stats: std::rc::Rc::new(|_| {}),
                on_outline: std::rc::Rc::new(|_| {}),
                on_find_count: std::rc::Rc::new(|_| {}),
                set_status: std::rc::Rc::new(move |t| store.status.set(t)),
                open_file: std::rc::Rc::new(|_, _| {}),
            };
            view! { <Viewer ctx=ctx/> }.into_any()
        }
        Some(Current::Entry { is_dir: true, .. }) => {
            view! { <div class="empty-state"><p class="muted">"Folder view is ported in stage 3."</p></div> }.into_any()
        }
        _ => view! {
            <div class="empty-state">
                <div class="big-icon" inner_html=icon("library", "")></div>
                <h2>"NoteDeck (Rust UI preview)"</h2>
                <p class="muted">"Pick a file in the sidebar."</p>
            </div>
        }
        .into_any(),
    }
}
