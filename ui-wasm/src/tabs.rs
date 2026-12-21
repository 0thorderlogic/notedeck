//! Tab bar (port of `renderTabs` / `bindTabBar` in `ui/app.js`).

use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::{JsCast, JsValue};

use notedeck_types::Node;

use crate::dialogs::{modal, Btn, CtxItem, Field, ModalSpec};
use crate::state::{use_store, Current, Store, Target};
use crate::util::{
    attr, base_name, closest, context_menu, icon_view, kind_icon_view, query, request_frame, scroll_nearest, spawn, timeout,
    toast, toast_err,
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

async fn close_all(store: Store) {
    if !store.confirm_leave().await {
        return;
    }
    store.tabs.set(Vec::new());
    store.persist_tabs();
    store.show_home();
}

fn reorder(store: Store, from: usize, to: usize) {
    store.tabs.update(|tabs| {
        if from < tabs.len() && to < tabs.len() {
            let t = tabs.remove(from);
            tabs.insert(to, t);
        }
    });
    store.persist_tabs();
}

/// Open the find bar once the tab's viewer is ready.
fn find_when_ready(store: Store, t: Target, tries: u32) {
    if !store.is_current(t.root, &t.path) || store.open_find() {
        return;
    }
    if tries == 0 {
        toast("This file can't be searched", "info");
        return;
    }
    timeout(150, move || find_when_ready(store, t.clone(), tries - 1));
}

async fn find_in_tab(store: Store, t: Target) {
    if !store.is_current(t.root, &t.path) {
        store.reveal_in_tree(t.root, &t.path);
        store.open_entry(t.root, &t.path, None).await;
    }
    find_when_ready(store, t, 20);
}

async fn move_to_window(store: Store, t: Target) {
    let active = store.is_current(t.root, &t.path);
    // Save first: the new window reads the file from disk.
    if active {
        if !store.confirm_leave().await {
            return;
        }
        store.flush_notes_save().await;
    }
    if let Err(e) = crate::tauri::invoke_unit("open_tab_window", &json!({"root": t.root, "path": t.path})).await {
        toast_err(e);
        return;
    }
    let idx = store.tabs.with_untracked(|v| v.iter().position(|x| x.root == t.root && x.path == t.path));
    if let Some(i) = idx {
        store.close_tab(i).await;
    }
}

/// Every folder below `nodes`, except `skip` and what is inside it.
fn folders(nodes: &[Node], skip: &str, out: &mut Vec<String>) {
    for n in nodes.iter().filter(|n| n.is_dir && n.path != skip) {
        out.push(n.path.clone());
        folders(n.children.as_deref().unwrap_or_default(), skip, out);
    }
}

/// Move the file or folder itself, chosen from a list of the libraries' folders.
async fn move_to_folder(store: Store, t: Target) {
    let here = t.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mut roots: Vec<u32> = store.config.with_untracked(|c| c.roots.iter().map(|r| r.id).collect());
    roots.sort_by_key(|r| *r != t.root); // this library first
    let mut dests: Vec<(u32, String)> = Vec::new();
    for r in roots {
        let mut dirs = vec![String::new()];
        store.trees.with_untracked(|trees| {
            if let Some(nodes) = trees.get(&r) {
                folders(nodes, if r == t.root { &t.path } else { "" }, &mut dirs);
            }
        });
        dests.extend(dirs.into_iter().filter(|d| r != t.root || d != here).map(|d| (r, d)));
    }
    if dests.is_empty() {
        toast("There is no other folder to move this to", "info");
        return;
    }
    let options = dests
        .iter()
        .enumerate()
        .map(|(i, (r, d))| {
            let lib = store.root_name(*r);
            (i.to_string(), if d.is_empty() { lib } else { format!("{lib} / {d}") })
        })
        .collect();
    let mut spec = ModalSpec::new(&format!("Move \u{201c}{}\u{201d}", base_name(&t.path)));
    spec.fields = vec![Field::select("dest", "To folder", "0", options)];
    spec.buttons = vec![Btn::cancel(), Btn::primary("Move", "move")];
    let Some(r) = modal(spec).await else { return };
    let Some((root, dir)) = r.text("dest").parse::<usize>().ok().and_then(|i| dests.get(i).cloned()) else { return };
    if root == t.root {
        store.move_entry(root, &t.path, &dir).await;
    } else {
        store.move_entry_cross_root(t.root, &t.path, root, &dir).await;
    }
}

fn open_tab_menu(store: Store, ev: web_sys::MouseEvent, idx: usize, t: Target) {
    let tabs = store.tabs.get_untracked();
    let last = tabs.len().saturating_sub(1);
    let rel_path = if t.path.is_empty() { store.root_name(t.root) } else { t.path.clone() };
    let (reveal_root, reveal_path) = (t.root, t.path.clone());
    let (fm_root, fm_path) = (t.root, t.path.clone());

    let mut items: Vec<CtxItem> = vec![CtxItem::new("Close", "x", move || {
        spawn(async move { store.close_tab(idx).await });
    })
    .hint("Ctrl+W")];

    if last > 0 {
        items.push(CtxItem::new("Close Others", "", move || {
            spawn(async move { close_others(store, idx).await });
        }));
    }
    if idx < last {
        items.push(CtxItem::new("Close to Right", "", move || {
            spawn(async move { close_to_right(store, idx).await });
        }));
    }
    if last > 0 {
        items.push(CtxItem::new("Close All", "", move || {
            spawn(async move { close_all(store).await });
        }));
    }

    items.push(CtxItem::sep());
    // The library itself (empty path) is renamed from the sidebar.
    if !t.path.is_empty() {
        let (root, p) = (t.root, t.path.clone());
        items.push(CtxItem::new("Rename\u{2026}", "edit", move || {
            let p = p.clone();
            spawn(async move { store.rename_entry(root, &p).await });
        }).hint("F2"));
    }
    if !t.is_dir {
        let t = t.clone();
        items.push(CtxItem::new("Find in File", "search", move || {
            let t = t.clone();
            spawn(async move { find_in_tab(store, t).await });
        }).hint("Ctrl+F"));
    }

    // SSH libraries stay in one window (see `open_tab_window`).
    let remote = store.config.with_untracked(|c| c.roots.iter().any(|r| r.id == t.root && r.path.starts_with("ssh://")));
    let has_new_window = !remote && (last > 0 || crate::tauri::window_target().is_none());
    // A library tab has nothing to rename or find: don't stack two separators.
    if (last > 0 || !t.path.is_empty() || has_new_window) && items.last().is_some_and(|i| !i.sep) {
        items.push(CtxItem::sep());
    }
    if last > 0 {
        let mut sub = Vec::new();
        if idx > 0 {
            sub.push(CtxItem::new("Move Left", "arrowLeft", move || reorder(store, idx, idx - 1)));
        }
        if idx < last {
            sub.push(CtxItem::new("Move Right", "arrowRight", move || reorder(store, idx, idx + 1)));
        }
        if idx > 0 {
            sub.push(CtxItem::new("Move to Start", "", move || reorder(store, idx, 0)));
        }
        if idx < last {
            sub.push(CtxItem::new("Move to End", "", move || reorder(store, idx, last)));
        }
        items.push(CtxItem::submenu("Reorder", "list", sub));
    }
    if !t.path.is_empty() {
        let t = t.clone();
        items.push(CtxItem::new("Move to Folder\u{2026}", "folder", move || {
            let t = t.clone();
            spawn(async move { move_to_folder(store, t).await });
        }));
    }
    if has_new_window {
        let t = t.clone();
        items.push(CtxItem::new("Move to New Window", "external", move || {
            let t = t.clone();
            spawn(async move { move_to_window(store, t).await });
        }));
    }

    if items.last().is_some_and(|i| !i.sep) {
        items.push(CtxItem::sep());
    }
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
