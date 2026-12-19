//! Tab bar (port of `renderTabs` / `bindTabBar` in `ui/app.js`).

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::state::{use_store, Current};
use crate::util::{attr, base_name, closest, icon_view, kind_icon_view, query, request_frame, scroll_nearest, spawn};

#[component]
pub fn TabBar() -> impl IntoView {
    let store = use_store();

    // Keep the active tab visible.
    Effect::new(move |_| {
        store.current.track();
        store.tabs.track();
        request_frame(|| {
            if let Some(el) = query("#tab-bar .tab.active") {
                scroll_nearest(&el);
            }
        });
    });

    let click = move |ev: web_sys::MouseEvent| {
        let e: web_sys::Event = ev.clone().into();
        if let Some(b) = closest(&e, "[data-close]") {
            ev.stop_propagation();
            if let Ok(i) = attr(&b, "data-close").parse::<usize>() {
                spawn(async move { store.close_tab(i).await });
            }
            return;
        }
        let Some(tab) = closest(&e, ".tab") else { return };
        let Some(t) = attr(&tab, "data-i").parse::<usize>().ok().and_then(|i| store.tabs.get_untracked().get(i).cloned()) else { return };
        store.reveal_in_tree(t.root, &t.path);
        spawn(async move { store.open_entry(t.root, &t.path, None).await });
    };
    let aux = move |ev: web_sys::MouseEvent| {
        if ev.button() != 1 {
            return;
        }
        let e: web_sys::Event = ev.clone().dyn_into().unwrap();
        let Some(tab) = closest(&e, ".tab") else { return };
        ev.prevent_default();
        if let Ok(i) = attr(&tab, "data-i").parse::<usize>() {
            spawn(async move { store.close_tab(i).await });
        }
    };

    view! {
        <div id="tab-bar" role="tablist" on:click=click on:auxclick=aux>
            {move || {
                let cur = store.current.get();
                let dirty = store.dirty.get();
                store.config.track();
                store.tabs.get().into_iter().enumerate().map(|(i, t)| {
                    let active = matches!(&cur, Some(Current::Entry { root, path, .. }) if *root == t.root && *path == t.path);
                    let is_dirty = active && dirty;
                    let rname = store.root_name(t.root);
                    let label = if t.path.is_empty() { rname.clone() } else { base_name(&t.path).to_string() };
                    let title = format!("{}{}", rname, if t.path.is_empty() { String::new() } else { format!(" / {}", t.path) });
                    let kind = if t.kind.is_empty() { "file".to_string() } else { t.kind.clone() };
                    view! {
                        <div class="tab" class:active=active class:dirty=is_dirty role="tab" aria-selected=active.to_string() data-i=i title=title>
                            {kind_icon_view(kind, || false)}
                            <span class="tab-title">{label}</span>
                            <span class="tab-dirty" aria-label="Unsaved changes"></span>
                            <button class="tab-close" data-close=i title="Close tab (Ctrl+W)">{icon_view("x", "")}</button>
                        </div>
                    }
                }).collect_view()
            }}
        </div>
    }
}
