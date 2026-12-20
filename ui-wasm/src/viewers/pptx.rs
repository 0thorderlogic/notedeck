//! PowerPoint viewer (port of `viewers.js` `pptxView`). OWNER: documents agent.
//!
//! Each slide arrives as a self-contained, sanitized HTML fragment (positioned in percentages,
//! sized in cqw so it scales with the card). Pictures load from the `__docx/<token>/` route until
//! `drop_preview(token)`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use leptos::html;
use leptos::prelude::*;
use notedeck_types::PptxPreview;
use serde::Serialize;
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::common::DomFinder;
use super::docx::{drop_preview, finder_api, intercept_link};
use super::pdf::PdfPane;
use super::{ViewerApi, ViewerCtx};
use crate::tauri::{invoke, invoke_bytes};
use crate::util::esc;

#[derive(Serialize)]
struct PathArgs<'a> {
    root: u32,
    path: &'a str,
}

#[component]
pub fn PptxView(ctx: ViewerCtx) -> impl IntoView {
    let store = crate::state::use_store();
    let no_lo = !ctx.has_libreoffice;
    let list_ref = NodeRef::<html::Div>::new();
    let info = RwSignal::new_local("Loading slides…".to_string());
    // Some(pdf bytes) once the high-fidelity preview replaced the slide view.
    let hifi: RwSignal<Option<js_sys::Uint8Array>, LocalStorage> = RwSignal::new_local(None);
    let token: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    // Set when the component unmounts or the hifi view takes over: late results are discarded.
    let gone = Arc::new(AtomicBool::new(false));
    let cur_path = Rc::new(RefCell::new(ctx.path.clone()));

    // Drop the staged deck exactly once, whichever of cleanup / hifi switch comes first.
    let release = {
        let (token, gone) = (token.clone(), gone.clone());
        move || {
            gone.store(true, Ordering::SeqCst);
            if let Some(t) = token.lock().ok().and_then(|mut g| g.take()) {
                drop_preview(t);
            }
        }
    };
    {
        let release = release.clone();
        on_cleanup(move || release());
    }

    let finder = DomFinder::new(move || list_ref.try_get_untracked().flatten().map(|d| d.unchecked_into::<Element>()));

    // Load the slides.
    {
        let (ctx, token, gone, cur_path, finder) =
            (ctx.clone(), token.clone(), gone.clone(), cur_path.clone(), finder.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let path = cur_path.borrow().clone();
            let res: Result<PptxPreview, String> = invoke("render_pptx", &PathArgs { root: ctx.root, path: &path }).await;
            // The node ref is disposed together with the component, so only read it while mounted.
            let list = if gone.load(Ordering::SeqCst) { None } else { list_ref.try_get_untracked().flatten() };
            if gone.load(Ordering::SeqCst) || list.is_none() {
                if let Ok(d) = res {
                    drop_preview(d.token);
                }
                return;
            }
            let list = list.unwrap();
            match res {
                Ok(deck) => {
                    *token.lock().unwrap() = Some(deck.token);
                    let n = deck.slide_count;
                    info.set(format!("{n} slide{}", if n == 1 { "" } else { "s" }));
                    (ctx.set_status)(format!("{n} slides"));
                    let doc = web_sys::window().and_then(|w| w.document()).expect("document");
                    let frag = doc.create_document_fragment();
                    for (i, html) in deck.slides.iter().enumerate() {
                        let card = doc.create_element("div").expect("div");
                        card.set_class_name("slide-card");
                        let _ = card.set_attribute("data-i", &i.to_string());
                        card.set_inner_html(html);
                        let no = doc.create_element("span").expect("span");
                        no.set_class_name("slide-no");
                        let _ = no.set_attribute("data-n", &(i + 1).to_string());
                        let _ = card.append_child(&no);
                        let _ = frag.append_child(&card);
                    }
                    let _ = list.append_child(&frag);
                }
                Err(e) => {
                    list.set_inner_html(&format!(
                        r#"<div class="empty-state"><p>This presentation could not be previewed: {}</p></div>"#,
                        esc(&e)
                    ));
                }
            }
            let (find, clear) = finder_api(&finder, ctx.on_find_count.clone());
            let cp = cur_path.clone();
            (ctx.register)(ViewerApi {
                can_edit: false,
                find: Some(find),
                clear_find: Some(clear),
                set_path: Some(Rc::new(move |p| *cp.borrow_mut() = p)),
                ..Default::default()
            });
        });
    }

    let ctx_h = ctx.clone();
    let gone_h = gone.clone();
    let on_hifi = move || {
        if no_lo {
            return;
        }
        let (ctx, cur_path, release, gone) = (ctx_h.clone(), cur_path.clone(), release.clone(), gone_h.clone());
        info.set("Converting with LibreOffice…".into());
        wasm_bindgen_futures::spawn_local(async move {
            let path = cur_path.borrow().clone();
            let res = invoke_bytes("convert_to_pdf", &PathArgs { root: ctx.root, path: &path }).await;
            if gone.load(Ordering::SeqCst) {
                return; // unmounted while converting
            }
            match res {
                Ok(bytes) => {
                    release();
                    hifi.set(Some(bytes));
                }
                Err(e) => {
                    (ctx.set_status)(e);
                    info.set(String::new());
                }
            }
        });
    };
    let on_hifi = StoredValue::new_local(Rc::new(on_hifi) as Rc<dyn Fn()>);
    let ctx_sv = StoredValue::new_local(ctx);

    let title = if no_lo {
        "Install LibreOffice to enable high-fidelity previews"
    } else {
        "Render with LibreOffice for best fidelity"
    };
    // The PDF pane replaces the slide view when the hifi bytes arrive.
    move || match hifi.get() {
        Some(bytes) => view! { <PdfPane ctx=ctx_sv.get_value() bytes=bytes note="LibreOffice preview"/> }.into_any(),
        None => {
            let on_hifi = on_hifi.get_value();
            let set_status = ctx_sv.get_value().set_status;
            view! {
                <div class="slides-wrap">
                    <div class="sub-toolbar">
                        <span class="note-badge">"Preview"</span>
                        <span class="muted slide-info">{move || info.get()}</span>
                        <span class="grow"></span>
                        {super::pdf::night_paper_button(store)}
                        <button class="btn small" data-a="hifi" disabled=no_lo title=title on:click=move |_| on_hifi()>
                            "High-fidelity preview"
                        </button>
                    </div>
                    <div class="slides-scroll" class:paper-dim=move || super::pdf::paper_dim_active(store) node_ref=list_ref on:click=move |ev: web_sys::MouseEvent| {
                        intercept_link(ev, None, false, set_status.clone());
                    }></div>
                </div>
            }
            .into_any()
        }
    }
}
