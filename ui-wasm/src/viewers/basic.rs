//! Image viewer and the "can't preview" fallback. OWNER: text-viewers agent.

use leptos::prelude::*;

use super::{ViewerApi, ViewerCtx};
use crate::util::{base_name, file_url};

#[component]
pub fn ImageView(ctx: ViewerCtx) -> impl IntoView {
    (ctx.register)(ViewerApi::default());
    let src = file_url(ctx.root, &ctx.path, "");
    view! { <div class="image-view"><img src=src alt=base_name(&ctx.path).to_string()/></div> }
}

/// viewers.js `otherView(ctx, message)`.
#[component]
pub fn OtherView(ctx: ViewerCtx, #[prop(optional)] message: String) -> impl IntoView {
    (ctx.register)(ViewerApi::default());
    let name = base_name(&ctx.path).to_string();
    let msg = if message.is_empty() { "NoteDeck can't preview this file type.".to_string() } else { message };
    view! {
        <div class="empty-state">
            <h2>{name}</h2>
            <p class="muted">{msg}</p>
        </div>
    }
}
