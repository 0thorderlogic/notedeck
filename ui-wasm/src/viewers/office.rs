//! Legacy office documents (.doc .odt .ppt .odp .rtf) via LibreOffice (port of `officeView`).
//! OWNER: documents agent.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use leptos::prelude::*;
use serde::Serialize;

use super::basic::OtherView;
use super::pdf::PdfPane;
use super::ViewerCtx;
use crate::tauri::invoke_bytes;

#[derive(Serialize)]
struct PathArgs<'a> {
    root: u32,
    path: &'a str,
}

#[derive(Clone)]
enum Phase {
    Loading,
    Pdf(js_sys::Uint8Array),
    Failed(String),
}

#[component]
pub fn OfficeView(ctx: ViewerCtx) -> impl IntoView {
    let phase: RwSignal<Phase, LocalStorage> = RwSignal::new_local(Phase::Loading);
    let destroyed = Arc::new(AtomicBool::new(false));
    {
        let destroyed = destroyed.clone();
        on_cleanup(move || destroyed.store(true, Ordering::SeqCst));
    }
    {
        let ctx = ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let res = invoke_bytes("convert_to_pdf", &PathArgs { root: ctx.root, path: &ctx.path }).await;
            if destroyed.load(Ordering::SeqCst) {
                return;
            }
            match res {
                Ok(bytes) => {
                    phase.set(Phase::Pdf(bytes));
                }
                Err(e) => phase.set(Phase::Failed(e)),
            }
        });
    }
    let ctx_sv = StoredValue::new_local(ctx);
    move || match phase.get() {
        Phase::Loading => view! {
            <div class="empty-state"><div class="spinner"></div><p>"Preparing preview with LibreOffice…"</p></div>
        }
        .into_any(),
        Phase::Pdf(bytes) => view! { <PdfPane ctx=ctx_sv.get_value() bytes=bytes note="LibreOffice preview"/> }.into_any(),
        Phase::Failed(msg) => view! { <OtherView ctx=ctx_sv.get_value() message=msg/> }.into_any(),
    }
}
