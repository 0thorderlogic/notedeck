//! Companion-notes drawer (port of the notes section of `ui/app.js`).

use std::cell::RefCell;
use std::rc::Rc;

use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::JsCast;

use crate::state::{use_store, Current, Store};
use crate::tauri::invoke;
use crate::util::{
    add_listener, base_name, body_class, icon_view, query, set_root_var, spawn, storage_set, time_hm, timeout, toast,
};

impl Store {
    /// The drawer is shown for an open file while notes are switched on.
    pub fn notes_visible(self) -> bool {
        self.notes_open.get() && self.current.with(|c| matches!(c, Some(Current::Entry { is_dir: false, .. })))
    }

    pub fn toggle_notes(self, force: Option<bool>) {
        let on = force.unwrap_or(!self.notes_open.get_untracked());
        self.notes_open.set(on);
        storage_set("notesOpen", if on { "1" } else { "0" });
        if on {
            spawn(async move { self.sync_notes_drawer().await });
            timeout(0, move || {
                if !self.notes_preview.get_untracked() {
                    if let Some(el) = query("#notes-editor").and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
                        let _ = el.focus();
                    }
                }
            });
        }
    }

    pub async fn render_notes_preview(self) {
        let body = self.notes_body.get_untracked();
        if body.trim().is_empty() {
            self.notes_html.set(r#"<p class="notes-preview-empty">No companion note yet.</p>"#.into());
            return;
        }
        match invoke::<_, String>("render_markdown", &json!({"text": body})).await {
            Ok(h) => self.notes_html.set(h),
            Err(_) => self.notes_html.set(crate::util::esc(&body)),
        }
    }

    pub async fn flush_notes_save(self) {
        if !self.notes_dirty.get_value() {
            return;
        }
        let Some(target) = self.notes_target.get_untracked() else { return };
        self.notes_timer.with_value(|t| t.clear());
        self.save_note_now(target, self.notes_body.get_untracked()).await;
    }

    pub async fn save_note_now(self, target: (u32, String), body: String) {
        match invoke::<_, bool>("save_file_note", &json!({"root": target.0, "path": target.1, "body": body})).await {
            Ok(has_note) => {
                if self.notes_target.get_untracked().as_ref() == Some(&target) {
                    self.notes_dirty.set_value(false);
                    self.notes_status.set(if has_note { format!("Saved {}", time_hm()) } else { "Empty".into() });
                }
                if self.is_current(target.0, &target.1) {
                    self.meta.update(|m| m.has_note = has_note);
                }
            }
            Err(e) => {
                self.notes_status.set("Save failed".into());
                toast(format!("Couldn't save companion note: {e}"), "error");
            }
        }
    }

    pub async fn sync_notes_drawer(self) {
        let Some(Current::Entry { root, path, is_dir: false, .. }) = self.current.get_untracked() else {
            self.notes_target.set(None);
            return;
        };
        let target = (root, path);
        self.notes_target.set(Some(target.clone()));
        if !self.notes_open.get_untracked() {
            return;
        }
        self.notes_dirty.set_value(false);
        self.notes_status.set("Loading\u{2026}".into());
        self.notes_body.set(String::new());
        match invoke::<_, String>("get_file_note", &json!({"root": target.0, "path": target.1})).await {
            Ok(body) => {
                if self.notes_target.get_untracked().as_ref() != Some(&target) {
                    return;
                }
                let has = !body.trim().is_empty();
                self.notes_body.set(body);
                self.meta.update(|m| m.has_note = has);
                self.notes_status.set(if has { "Saved".into() } else { "Empty".into() });
                if self.notes_preview.get_untracked() {
                    self.render_notes_preview().await;
                }
            }
            Err(_) => self.notes_status.set("Unavailable".into()),
        }
    }
}

#[component]
pub fn NotesDrawer() -> impl IntoView {
    let store = use_store();
    let set_preview = move |on: bool| {
        store.notes_preview.set(on);
        if on {
            spawn(async move { store.render_notes_preview().await });
        }
    };
    let on_input = move |ev: web_sys::Event| {
        let Some(target) = store.notes_target.get_untracked() else { return };
        let v = event_target_value(&ev);
        store.notes_body.set(v.clone());
        store.notes_dirty.set_value(true);
        store.notes_status.set("Saving\u{2026}".into());
        store.notes_timer.with_value(|t| {
            t.set(600, move || {
                spawn(async move { store.save_note_now(target, v).await });
            })
        });
    };
    let pointerdown = move |ev: web_sys::PointerEvent| {
        let Some(el) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let _ = el.set_pointer_capture(ev.pointer_id());
        body_class("resizing-notes", true);
        let et: web_sys::EventTarget = el.into();
        let handles: Rc<RefCell<Vec<crate::util::Listener>>> = Rc::new(RefCell::new(Vec::new()));
        let mv = add_listener(&et, "pointermove", move |e| {
            let Ok(pe) = e.dyn_into::<web_sys::PointerEvent>() else { return };
            let iw = web_sys::window().and_then(|w| w.inner_width().ok()).and_then(|v| v.as_f64()).unwrap_or(0.0);
            let w = ((iw - pe.client_x() as f64) as i64).clamp(280, 480) as u32;
            store.notes_width.set(w);
            set_root_var("--notes-w", &format!("{w}px"));
        });
        handles.borrow_mut().push(mv);
        let h2 = handles.clone();
        let up = add_listener(&et, "pointerup", move |_| {
            for h in h2.borrow_mut().drain(..) {
                h.remove();
            }
            body_class("resizing-notes", false);
            storage_set("notesWidth", &store.notes_width.get_untracked().to_string());
        });
        handles.borrow_mut().push(up);
    };
    view! {
        <div id="notes-resizer" hidden=move || !store.notes_visible() on:pointerdown=pointerdown></div>
        <aside id="notes-drawer" hidden=move || !store.notes_visible()>
            <div class="notes-head">
                <div class="notes-title">
                    <strong>"Companion note"</strong>
                    <span id="notes-file-label">{move || store.notes_target.with(|t| t.as_ref().map(|(_, p)| base_name(p).to_string()).unwrap_or_else(|| "No file selected".into()))}</span>
                </div>
                <div class="seg">
                    <button class="seg-btn" id="notes-mode-edit" title="Edit note" class:active=move || !store.notes_preview.get() on:click=move |_| set_preview(false)>{icon_view("edit", "")}</button>
                    <button class="seg-btn" id="notes-toggle-preview" title="Preview note" class:active=move || store.notes_preview.get() on:click=move |_| set_preview(!store.notes_preview.get_untracked())>{icon_view("eye", "")}</button>
                </div>
                <button class="icon-btn small" id="notes-close" title="Close notes (Alt+N)" on:click=move |_| store.toggle_notes(Some(false))>{icon_view("x", "")}</button>
            </div>
            <div class="notes-body">
                <textarea id="notes-editor" class="notes-editor" placeholder="Notes on this file, in Markdown" spellcheck="true"
                    hidden=move || store.notes_preview.get()
                    prop:value=move || store.notes_body.get() on:input=on_input></textarea>
                <div id="notes-preview" class="notes-preview" hidden=move || !store.notes_preview.get() inner_html=move || store.notes_html.get()></div>
            </div>
            <div class="notes-foot"><span id="notes-status">{move || store.notes_status.get()}</span><span>"Markdown"</span></div>
        </aside>
    }
}
