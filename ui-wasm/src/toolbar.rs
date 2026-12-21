//! Toolbar (port of `renderFile` / `renderFolder` / `buildNavGroup` / `breadcrumb` toolbars).

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::state::{use_store, Current, MainView, Store, Target};
use crate::util::{attr, closest, icon_view, spawn, toast_err};
use crate::viewers::EDITABLE;

#[component]
fn NavGroup() -> impl IntoView {
    let store = use_store();
    view! {
        <div class="nav-group">
            <button class="icon-btn" id="tb-sidebar-toggle" title="Toggle sidebar (Ctrl+\\)"
                hidden=move || !store.sidebar_collapsed.get() on:click=move |_| store.toggle_sidebar()>{icon_view("panelLeft", "")}</button>
            <button class="icon-btn" id="tb-back" title="Back (Alt+Left)"
                disabled={move || store.hist_idx.get() <= 0} on:click=move |_| spawn(async move { store.nav_history(-1).await })>{icon_view("arrowLeft", "")}</button>
            <button class="icon-btn" id="tb-fwd" title="Forward (Alt+Right)"
                disabled={move || store.hist_idx.get() >= store.history.with(|h| h.len() as i32) - 1}
                on:click=move |_| spawn(async move { store.nav_history(1).await })>{icon_view("arrowRight", "")}</button>
        </div>
        <span class="tb-sep"></span>
    }
}

#[component]
fn Breadcrumb(root: u32, path: String) -> impl IntoView {
    let store = use_store();
    let parts: Vec<String> = if path.is_empty() { vec![] } else { path.split('/').map(String::from).collect() };
    let mut acc = String::new();
    let n = parts.len();
    let mut crumbs = vec![view! {
        <button class="crumb" data-path="">{icon_view("library", "")}{move || store.root_name(root)}</button>
    }
    .into_any()];
    for (i, p) in parts.into_iter().enumerate() {
        acc = if acc.is_empty() { p.clone() } else { format!("{acc}/{p}") };
        crumbs.push(view! { <span class="crumb-sep">"/"</span> }.into_any());
        if i == n - 1 {
            crumbs.push(view! { <span class="crumb current">{p}</span> }.into_any());
        } else {
            crumbs.push(view! { <button class="crumb" data-path=acc.clone()>{p}</button> }.into_any());
        }
    }
    view! {
        <nav class="breadcrumb" on:click=move |ev: web_sys::MouseEvent| {
            let e: web_sys::Event = ev.into();
            if let Some(b) = closest(&e, "button.crumb") {
                let p = attr(&b, "data-path");
                spawn(async move { store.open_entry(root, &p, None).await });
            }
        }>{crumbs}</nav>
    }
}

fn button_rect(ev: &web_sys::MouseEvent) -> (f64, f64) {
    ev.current_target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .map(|el| {
            let r = el.get_bounding_client_rect();
            (r.left(), r.bottom() + 4.0)
        })
        .unwrap_or((0.0, 0.0))
}

#[component]
pub fn Toolbar() -> impl IntoView {
    let store = use_store();
    view! {
        <header id="toolbar">
            {move || {
                let main = store.main.get();
                let cur = store.current.get();
                match (main, cur) {
                    (MainView::File(_), Some(Current::Entry { root, path, kind, .. })) => view! { <NavGroup/><Breadcrumb root=root path=path.clone()/><FileActions kind=kind/> }.into_any(),
                    (MainView::Folder, Some(Current::Entry { root, path, .. })) => view! { <NavGroup/><Breadcrumb root=root path=path.clone()/><FolderActions root=root path=path/> }.into_any(),
                    (MainView::Tag(t), _) => view! {
                        <NavGroup/>
                        <nav class="breadcrumb"><span class="crumb current">{icon_view("tag", "")}{format!("#{t}")}</span></nav>
                    }.into_any(),
                    (MainView::Missing(name), _) => view! {
                        <NavGroup/>
                        <div class="breadcrumb"><span class="crumb current">{name}</span></div>
                    }.into_any(),
                    _ => view! {
                        <NavGroup/>
                        <nav class="breadcrumb"><span class="crumb current">"NoteDeck"</span></nav>
                    }.into_any(),
                }
            }}
            <crate::presence::Presence/>
        </header>
    }
}

#[component]
fn FolderActions(root: u32, path: String) -> impl IntoView {
    let store = use_store();
    let (p1, p2, p3, p4) = (path.clone(), path.clone(), path.clone(), path);
    view! {
        <div class="tb-actions">
            <button class="btn small" id="fd-note" on:click=move |_| { let p = p1.clone(); spawn(async move { store.new_note(root, &p).await }) }>{icon_view("plus", "")}<span>"New note"</span></button>
            <button class="btn small" id="fd-folder" on:click=move |_| { let p = p2.clone(); spawn(async move { store.new_folder(root, &p).await }) }>{icon_view("folder", "")}<span>"New folder"</span></button>
            <button class="btn small" id="fd-import" on:click=move |_| { let p = p3.clone(); spawn(async move { store.import_dialog(root, &p).await }) }>{icon_view("import", "")}<span>"Import"</span></button>
            <button class="icon-btn" id="fd-more" title="More" on:click=move |ev: web_sys::MouseEvent| {
                let (x, y) = button_rect(&ev);
                store.entry_menu(x, y, Target { root, path: p4.clone(), kind: "folder".into(), is_dir: true }, true);
            }>{icon_view("more", "")}</button>
        </div>
    }
}

#[component]
fn FileActions(kind: String) -> impl IntoView {
    let store = use_store();
    let editable = EDITABLE.contains(&kind.as_str());
    let has_outline = kind == "markdown" || kind == "docx";
    let kind2 = kind.clone();
    view! {
        <div class="tb-actions">
            <div class="tags-edit">
                {move || store.meta.with(|m| m.tags.clone()).into_iter().map(|t| {
                    let t2 = t.clone();
                    view! {
                        <span class="tag chip">{format!("#{t}")}
                            <button data-rm=t.clone() title="Remove tag" on:click=move |_| remove_tag(store, &t2)>{icon_view("x", "")}</button>
                        </span>
                    }
                }).collect_view()}
                <input class="tag-input" list="tag-options" placeholder="Add tag" spellcheck="false"
                    on:keydown=move |ev: web_sys::KeyboardEvent| tag_keydown(store, ev)/>
            </div>
            <button class="tb-note-btn" id="tb-notes" title="Companion note (Alt+N)"
                class:active=move || store.notes_visible() class:has-note=move || store.meta.with(|m| m.has_note)
                on:click=move |_| store.toggle_notes(None)>
                {icon_view("note", "")}<span>"Notes"</span><span class="note-dot"></span>
            </button>
            {editable.then(|| view! {
                <div class="seg">
                    <button class="seg-btn" id="tb-view" title="Preview (Ctrl+E)" class:active=move || !store.edit.get()
                        on:click=move |_| spawn(async move { store.set_edit(false).await })>{icon_view("eye", "")}<span>"View"</span></button>
                    <button class="seg-btn" id="tb-edit" title="Edit (Ctrl+E)" class:active=move || store.edit.get()
                        on:click=move |_| spawn(async move { store.set_edit(true).await })>{icon_view("edit", "")}<span>"Edit"</span></button>
                </div>
                <span class="tb-save-dot" title="All changes saved" aria-label="Saved"
                    hidden=move || !store.edit.get() || store.dirty.get()></span>
                <button class="btn primary small" id="tb-save" title="Save (Ctrl+S)"
                    hidden=move || !store.edit.get() || !store.dirty.get()
                    on:click=move |_| spawn(async move { store.save(false).await; })>{icon_view("save", "")}<span>"Save"</span></button>
            })}
            <div class="tb-action-group">
                <button class="icon-btn" id="tb-fav" title="Favorite" class:fav-on=move || store.meta.with(|m| m.favorite)
                    on:click=move |_| spawn(async move { store.toggle_favorite_current().await })>{icon_view("star", "")}</button>
                {has_outline.then(|| view! {
                    <button class="icon-btn" id="tb-outline" title="Table of contents" class:active=move || store.outline_open.get()
                        on:click=move |_| store.toggle_outline()>{icon_view("outline", "")}</button>
                })}
                <button class="icon-btn" id="tb-ext" title="Open with default app" on:click=move |_| {
                    if let Some(Current::Entry { root, path, .. }) = store.current.get_untracked() {
                        spawn(async move {
                            if let Err(e) = crate::tauri::invoke_unit("open_external", &serde_json::json!({"root": root, "path": path})).await {
                                toast_err(e);
                            }
                        });
                    }
                }>{icon_view("external", "")}</button>
                <button class="icon-btn" id="tb-more" title="More" on:click=move |ev: web_sys::MouseEvent| {
                    let (x, y) = button_rect(&ev);
                    if let Some(Current::Entry { root, path, .. }) = store.current.get_untracked() {
                        store.entry_menu(x, y, Target { root, path, kind: kind2.clone(), is_dir: false }, true);
                    }
                }>{icon_view("more", "")}</button>
            </div>
        </div>
    }
}

fn remove_tag(store: Store, tag: &str) {
    let Some(Current::Entry { root, path, .. }) = store.current.get_untracked() else { return };
    let tags: Vec<String> = store.meta.with_untracked(|m| m.tags.iter().filter(|t| *t != tag).cloned().collect());
    spawn(async move { store.save_tags(root, &path, tags).await });
}

fn tag_keydown(store: Store, ev: web_sys::KeyboardEvent) {
    let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) else { return };
    let Some(Current::Entry { root, path, .. }) = store.current.get_untracked() else { return };
    let value = input.value();
    let mut tags = store.meta.with_untracked(|m| m.tags.clone());
    let k = ev.key();
    if (k == "Enter" || k == ",") && !value.trim().is_empty() {
        ev.prevent_default();
        tags.extend(value.split(|c: char| c == ',' || c.is_whitespace()).map(String::from));
        input.set_value("");
    } else if k == "Backspace" && value.is_empty() && !tags.is_empty() {
        tags.pop();
    } else {
        return;
    }
    spawn(async move { store.save_tags(root, &path, tags).await });
}
