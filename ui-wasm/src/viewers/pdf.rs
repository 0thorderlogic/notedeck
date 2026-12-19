//! PDF viewer on pdf.js (viewers.js `pdfView`, `loadPdfJs`). OWNER: pdf-latex agent (stub).
//!
//! PUBLIC API (fixed: the documents agent's office/pptx views and the LaTeX editor use it):
//! - `PdfFileView(ctx)`: a library .pdf file (reads it with `read_bytes`).
//! - `PdfPane(ctx, bytes, note)`: PDF from bytes with the full toolbar (page nav, zoom, find),
//!   registering its `ViewerApi` through `ctx.register`. `note` is the badge text
//!   (e.g. "LibreOffice preview"). Used for LibreOffice conversions and pptx high fidelity.
//! The LaTeX editor's compact preview is internal to this agent (pdf.rs + latex.rs).

use leptos::prelude::*;

use super::{not_ported, ViewerCtx};

#[component]
pub fn PdfFileView(ctx: ViewerCtx) -> impl IntoView {
    not_ported(&ctx, "PDF")
}

#[component]
pub fn PdfPane(ctx: ViewerCtx, bytes: js_sys::Uint8Array, #[prop(optional, into)] note: String) -> impl IntoView {
    let _ = (bytes, note);
    not_ported(&ctx, "PDF")
}
