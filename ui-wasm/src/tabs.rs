//! Tab bar (port of `renderTabs` / `bindTabBar` in `ui/app.js`).

use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::{JsCast, JsValue};

use crate::dialogs::CtxItem;
use crate::state::{use_store, Current, Store, Target};
use crate::util::{
    attr, base_name, closest, context_menu, icon_view, kind_icon_view, query, request_frame, scroll_nearest, spawn, toast,
    toast_err,
};

fn sync_overflow(overflow: RwSignal<bool>) {
    if let Some(el) = query("#tab-bar") {
        let has_more = el.scroll_width() > el.client_width() + 1
            && el.scroll_left() + el.client_width() < el.scroll_width() - 1;
        overflow.set(has_more);
    }
}

fn copy_to_clipboard(text: String) {
    let copied = web_sys::window()
        .map(|w| w.navigator())
        .and_then(|nav| js_sys::Reflect::get(&nav, &JsValue::from_str("clipboard")).ok())
        .and_then(|cb| {
            let func = js_sys::Reflect::get(&cb, &JsValue::from_str("writeText")).ok()?;
            let f = func.dyn_into::<js_sys::Function>().ok()?;
            f.call1(&cb, &JsValue::from_str(&text)).ok()
        })
        .is_some();
    if copied {
        toast("Copied relative path", "info");
    } else {
        toast("Clipboard unavailable", "error");
    }
}

async fn close_others(store: Store, keep_idx: usize) {
    let tabs = store.tabs.get_untracked();
    let Some(keep) = tabs.get(keep_idx).cloned() else { return };
    if tabs.len() <= 1 {
        return;
    }
    let keep_active = store.is_current(keep.root, &keep.path);
    if !keep_active && !store.confirm_leave().await {
        return;
    }
    store.tabs.set(vec![keep.clone()]);
    store.persist_tabs();
    if !keep_active {
        store.reveal_in_tree(keep.root, &keep.path);
        store.open_entry(keep.root, &keep.path, None).await;
    }
}

async fn close_to_right(store: Store, idx: usize) {
    let mut tabs = store.tabs.get_untracked();
    if idx + 1 >= tabs.len() {
        return;
    }
    let closing_active = tabs[idx + 1..].iter().any(|t| store.is_current(t.root, &t.path));
    if closing_active && !store.confirm_leave().await {
        return;
    }
    tabs.truncate(idx + 1);
    let fallback = tabs.get(idx).cloned();
    store.tabs.set(tabs);
    store.persist_tabs();
    if closing_active {
        if let Some(t) = fallback {
            store.reveal_in_tree(t.root, &t.path);
            store.open_entry(t.root, &t.path, None).await;
        }
    }
}

fn open_tab_menu(store: Store, ev: web_sys::MouseEvent, idx: usize, t: Target) {
    let tabs = store.tabs.get_untracked();
    let has_others = tabs.len() > 1;
    let has_right = idx + 1 < tabs.len();
    let rel_path = if t.path.is_empty() { store.root_name(t.root) } else { t.path.clone() };
    let (reveal_root, reveal_path) = (t.root, t.path.clone());
    let (fm_root, fm_path) = (t.root, t.path.clone());

    let mut items: Vec<CtxItem> = vec![CtxItem::new("Close", "x", move || {
        spawn(async move { store.close_tab(idx).await });
    })
    .hint("Ctrl+W")];

    if has_others {
        items.push(CtxItem::new("Close Others", "x", move || {
            spawn(async move { close_others(store, idx).await });
        }));
    }
    if has_right {
        items.push(CtxItem::new("Close to Right", "arrowRight", move || {
            spawn(async move { close_to_right(store, idx).await });
        }));
    }
    items.push(CtxItem::sep());
    items.push(CtxItem::new("Copy Relative Path", "file", move || {
        copy_to_clipboard(rel_path.clone());
    }));
    items.push(CtxItem::new("Reveal in Folder", "folderOpen", move || {
        if store.sidebar_collapsed.get_untracked() {
            store.toggle_sidebar();
        }
        store.reveal_in_tree(reveal_root, &reveal_path);
        request_frame(|| {
            if let Some(el) = query("#trees .row.active") {
                scroll_nearest(&el);
            }
        });
        let p = fm_path.clone();
        spawn(async move {
            if let Err(e) = crate::tauri::invoke_unit("reveal", &json!({"root": fm_root, "path": p})).await {
                toast_err(e);
            }
        });
    }));

    context_menu(ev.client_x() as f64, ev.client_y() as f64, items);
}

#[component]
pub fn TabBar() -> impl IntoView {
    let store = use_store();
    let overflow = RwSignal::new(false);

    // Keep the active tab visible and update overflow mask state.
    Effect::new(move |_| {
        store.current.track();
        store.tabs.track();
        request_frame(move || {
            if let Some(el) = query("#tab-bar .tab.active") {
                scroll_nearest(&el);
            }
            sync_overflow(overflow);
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
    let on_wheel = move |ev: web_sys::WheelEvent| {
        let dy = ev.delta_y();
        let dx = ev.delta_x();
        if dy == 0.0 || dx.abs() > dy.abs() {
            return;
        }
        let Some(el) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        if el.scroll_width() > el.client_width() {
            ev.prevent_default();
            el.set_scroll_left(el.scroll_left() + dy as i32);
            sync_overflow(overflow);
        }
    };
    let on_ctx = move |ev: web_sys::MouseEvent| {
        let e: web_sys::Event = ev.clone().into();
        let Some(tab) = closest(&e, ".tab") else { return };
        let Ok(i) = attr(&tab, "data-i").parse::<usize>() else { return };
        let Some(t) = store.tabs.get_untracked().get(i).cloned() else { return };
        ev.prevent_default();
        open_tab_menu(store, ev, i, t);
    };

    view! {
        <div
            id="tab-bar"
            class:has-overflow=move || overflow.get()
            role="tablist"
            on:click=click
            on:auxclick=aux
            on:wheel=on_wheel
            on:scroll=move |_| sync_overflow(overflow)
            on:contextmenu=on_ctx
        >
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
