//! Global keyboard shortcuts and window-level handlers (port of `bindChrome` in app.js).

use leptos::ev;
use leptos::leptos_dom::helpers::{window_event_listener, window_event_listener_untyped};
use leptos::prelude::*;
use wasm_bindgen::JsValue;

use crate::dialogs::{cancel_modal, modal_open};
use crate::state::{Current, Store};
use crate::util::{closest, spawn};

pub fn install(store: Store) {
    let h = window_event_listener(ev::keydown, move |e| on_key(store, e));
    on_cleanup(move || h.remove());

    // Click outside the outline popover closes it.
    let h2 = window_event_listener_untyped("mousedown", move |e| {
        if store.outline_open.get_untracked() && closest(&e, "#toc-popover").is_none() && closest(&e, "#tb-outline").is_none() {
            store.close_outline();
        }
    });
    on_cleanup(move || h2.remove());

    // Warn before leaving with unsaved work.
    let h3 = window_event_listener_untyped("beforeunload", move |e| {
        if store.dirty.get_untracked() || store.notes_dirty.get_value() {
            e.prevent_default();
            let _ = js_sys::Reflect::set(&e, &JsValue::from_str("returnValue"), &JsValue::from_str(""));
        }
    });
    on_cleanup(move || h3.remove());
}

fn on_key(store: Store, e: web_sys::KeyboardEvent) {
    if modal_open() {
        if e.key() == "Escape" {
            e.prevent_default();
            e.stop_propagation();
            cancel_modal();
        }
        return;
    }
    if e.default_prevented() {
        return;
    }
    let ctrl = e.ctrl_key() || e.meta_key();
    let k = e.key().to_lowercase();
    let in_editor = {
        let ev: &web_sys::Event = e.as_ref();
        closest(ev, ".editor, #notes-editor").is_some()
    };
    let file_open = matches!(store.current.get_untracked(), Some(Current::Entry { is_dir: false, .. }));
    let has_find = store.viewer.get_value().is_some_and(|a| a.find.is_some());

    if ctrl && k == "k" && !in_editor {
        e.prevent_default();
        store.open_search();
    } else if ctrl && k == "o" && e.shift_key() {
        e.prevent_default();
        spawn(async move { store.add_root().await });
    } else if ctrl && k == "o" {
        e.prevent_default();
        spawn(async move { store.open_file().await });
    } else if ctrl && k == "p" {
        e.prevent_default();
        store.open_search();
    } else if ctrl && k == "s" {
        e.prevent_default();
        spawn(async move {
            store.save(false).await;
        });
    } else if ctrl && k == "e" {
        e.prevent_default();
        let on = !store.edit.get_untracked();
        spawn(async move { store.set_edit(on).await });
    } else if ctrl && k == "f" && has_find {
        e.prevent_default();
        store.open_find();
    } else if ctrl && k == "\\" {
        e.prevent_default();
        store.toggle_sidebar();
    } else if ctrl && k == "w" && !store.tabs.with_untracked(|t| t.is_empty()) {
        e.prevent_default();
        let idx = store.tabs.with_untracked(|t| t.iter().position(|x| store.is_current(x.root, &x.path)));
        if let Some(i) = idx {
            spawn(async move { store.close_tab(i).await });
        }
    } else if ctrl && e.key() == "Tab" {
        e.prevent_default();
        store.cycle_tab(if e.shift_key() { -1 } else { 1 });
    } else if e.alt_key() && k == "n" && file_open {
        e.prevent_default();
        store.toggle_notes(None);
    } else if e.alt_key() && e.key() == "ArrowLeft" {
        e.prevent_default();
        spawn(async move { store.nav_history(-1).await });
    } else if e.alt_key() && e.key() == "ArrowRight" {
        e.prevent_default();
        spawn(async move { store.nav_history(1).await });
    } else if ctrl && k == "n" {
        e.prevent_default();
        if let Some((root, dir)) = store.drop_target() {
            spawn(async move { store.new_note(root, &dir).await });
        }
    } else if e.key() == "F2" {
        if let Some(Current::Entry { root, path, .. }) = store.current.get_untracked() {
            if !path.is_empty() {
                e.prevent_default();
                spawn(async move { store.rename_entry(root, &path).await });
            }
        }
    } else if e.key() == "Escape" {
        store.close_search();
        if store.find_open.get_untracked() {
            store.close_find(false);
        }
        if store.outline_open.get_untracked() {
            store.close_outline();
        }
    }
}
