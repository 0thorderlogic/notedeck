//! `notefile://` URI scheme. Serves files from a library root so HTML notes
//! can load their relative CSS, images and scripts.
//!
//! URL shape: `notefile://localhost/<rootId>/<relative/path>` on Linux/macOS,
//! `http://notefile.localhost/<rootId>/<relative/path>` on Windows.
//! Add `?render=md&theme=dark` to get a Markdown file rendered as HTML.

use std::borrow::Cow;

use percent_encoding::percent_decode_str;
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager};

use crate::markdown;
use crate::state::AppState;

fn respond(status: StatusCode, mime: &str, body: Vec<u8>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Cow::Owned(body))
        .unwrap()
}

fn not_found(msg: &str) -> Response<Cow<'static, [u8]>> {
    respond(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", msg.as_bytes().to_vec())
}

pub fn handle(app: &AppHandle, req: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let uri = req.uri();
    let path = percent_decode_str(uri.path()).decode_utf8_lossy().into_owned();
    let mut parts = path.trim_start_matches('/').splitn(2, '/');
    let Some(root_id) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
        return not_found("bad library id");
    };
    let rel = parts.next().unwrap_or("");
    let state = app.state::<AppState>();
    let abs = match state.resolve(root_id, rel) {
        Ok(p) => p,
        Err(e) => return respond(StatusCode::FORBIDDEN, "text/plain", e.into_bytes()),
    };
    let query = uri.query().unwrap_or("");
    let render_md = query.split('&').any(|kv| kv == "render=md");
    let theme = if query.split('&').any(|kv| kv == "theme=dark") { "dark" } else { "light" };

    let bytes = match std::fs::read(&abs) {
        Ok(b) => b,
        Err(_) => return not_found("file not found"),
    };

    if render_md {
        let html = markdown::render(&String::from_utf8_lossy(&bytes));
        return respond(StatusCode::OK, "text/html; charset=utf-8", markdown::page(&html, theme, None).into_bytes());
    }

    let mime = mime_guess::from_path(&abs).first_or_octet_stream();
    let mime = match (mime.type_().as_str(), mime.subtype().as_str()) {
        ("text", _) => format!("{mime}; charset=utf-8"),
        _ => mime.to_string(),
    };
    respond(StatusCode::OK, &mime, bytes)
}
