//! Image viewer and the "can't preview" fallback. OWNER: text-viewers agent.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use wasm_bindgen::JsCast;

use super::{ViewerApi, ViewerCtx};
use crate::tauri::invoke_unit;
use crate::util::{base_name, file_url, icon};

#[path = "text_util.rs"]
pub mod text_util;

/// viewers.js `imageView`: fit-to-window, click toggles actual size.
#[component]
pub fn ImageView(ctx: ViewerCtx) -> impl IntoView {
    let path = StoredValue::new_local(ctx.path.clone());
    let set_path: std::rc::Rc<dyn Fn(String)> = std::rc::Rc::new(move |p| path.set_value(p));
    (ctx.register)(ViewerApi { can_edit: false, set_path: Some(set_path), ..ViewerApi::default() });

    let fit = RwSignal::new(true);
    let src = file_url(ctx.root, &ctx.path, &format!("t={}", js_sys::Date::now() as u64));
    let set_status = ctx.set_status.clone();
    view! {
        <div class="image-view" class:fit=move || fit.get()>
            <img alt="" src=src
                on:click=move |_| fit.update(|f| *f = !*f)
                on:load=move |e| {
                    if let Some(img) = e
                        .target()
                        .and_then(|t| t.dyn_into::<web_sys::HtmlImageElement>().ok())
                    {
                        set_status(format!(
                            "{} \u{d7} {}px \u{2014} click to toggle actual size",
                            img.natural_width(),
                            img.natural_height()
                        ));
                    }
                }/>
        </div>
    }
}

#[derive(Serialize)]
struct OpenArgs<'a> {
    root: u32,
    path: &'a str,
}

/// viewers.js `otherView(ctx, message)`.
#[component]
pub fn OtherView(ctx: ViewerCtx, #[prop(optional)] message: String) -> impl IntoView {
    let path = RwSignal::new(ctx.path.clone());
    let set_path: std::rc::Rc<dyn Fn(String)> = std::rc::Rc::new(move |p| path.set(p));
    (ctx.register)(ViewerApi { can_edit: false, set_path: Some(set_path), ..ViewerApi::default() });

    let msg = if message.is_empty() { "NoteDeck can't preview this file type.".to_string() } else { message };
    let (root, set_status) = (ctx.root, ctx.set_status.clone());
    let open = move |_| {
        let p = path.get_untracked();
        let set_status = set_status.clone();
        spawn_local(async move {
            if let Err(e) = invoke_unit("open_external", &OpenArgs { root, path: &p }).await {
                set_status(e);
            }
        });
    };
    view! {
        <div class="empty-state">
            <div class="big-icon" inner_html=icon("file", "")></div>
            <h2>{move || base_name(&path.get()).to_string()}</h2>
            <p class="muted">{msg}</p>
            <button class="btn primary" on:click=open>
                <span inner_html=icon("external", "")></span>" Open with default app"
            </button>
        </div>
    }
}
