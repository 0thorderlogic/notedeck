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

const ALLOWED_ORIGINS: &[&str] = &[
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
];

fn allowed_origin(req: &Request<Vec<u8>>) -> Option<&'static str> {
    let origin = req.headers().get(header::ORIGIN)?.to_str().ok()?;
    ALLOWED_ORIGINS.iter().copied().find(|&o| o == origin)
}

fn respond(
    status: StatusCode,
    mime: &str,
    body: Vec<u8>,
    origin: Option<&'static str>,
) -> Response<Cow<'static, [u8]>> {
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::VARY, "Origin");
    if let Some(o) = origin {
        builder = builder.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, o);
    }
    builder.body(Cow::Owned(body)).unwrap()
}

fn not_found(msg: &str, origin: Option<&'static str>) -> Response<Cow<'static, [u8]>> {
    respond(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", msg.as_bytes().to_vec(), origin)
}

pub fn handle(app: &AppHandle, req: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let origin = allowed_origin(req);
    let uri = req.uri();
    let path = percent_decode_str(uri.path()).decode_utf8_lossy().into_owned();
    let mut parts = path.trim_start_matches('/').splitn(2, '/');
    let Some(root_id) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
        return not_found("bad library id", origin);
    };
    let rel = parts.next().unwrap_or("");
    let state = app.state::<AppState>();
    let abs = match state.resolve(root_id, rel) {
        Ok(p) => p,
        Err(e) => return respond(StatusCode::FORBIDDEN, "text/plain", e.into_bytes(), origin),
    };
    let query = uri.query().unwrap_or("");
    let render_md = query.split('&').any(|kv| kv == "render=md");
    let theme = if query.split('&').any(|kv| kv == "theme=dark") { "dark" } else { "light" };

    let bytes = match std::fs::read(&abs) {
        Ok(b) => b,
        Err(_) => return not_found("file not found", origin),
    };

    if render_md {
        let html = markdown::render(&String::from_utf8_lossy(&bytes));
        return respond(
            StatusCode::OK,
            "text/html; charset=utf-8",
            markdown::page(&html, theme, None).into_bytes(),
            origin,
        );
    }

    let mime = mime_guess::from_path(&abs).first_or_octet_stream();
    let mime = match (mime.type_().as_str(), mime.subtype().as_str()) {
        ("text", _) => format!("{mime}; charset=utf-8"),
        _ => mime.to_string(),
    };
    respond(StatusCode::OK, &mime, bytes, origin)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req_with_origin(origin: Option<&str>) -> Request<Vec<u8>> {
        let mut b = Request::builder().uri("notefile://localhost/1/note.html");
        if let Some(o) = origin {
            b = b.header(header::ORIGIN, o);
        }
        b.body(Vec::new()).unwrap()
    }

    #[test]
    fn cors_allows_only_tauri_shell_origins() {
        assert_eq!(allowed_origin(&req_with_origin(Some("tauri://localhost"))), Some("tauri://localhost"));
        assert_eq!(allowed_origin(&req_with_origin(Some("http://tauri.localhost"))), Some("http://tauri.localhost"));
        assert_eq!(allowed_origin(&req_with_origin(Some("https://tauri.localhost"))), Some("https://tauri.localhost"));

        for blocked in [
            None,
            Some("null"),
            Some("*"),
            Some("notefile://localhost"),
            Some("http://notefile.localhost"),
            Some("https://evil.example"),
        ] {
            let resp = respond(StatusCode::OK, "text/plain", b"hi".to_vec(), allowed_origin(&req_with_origin(blocked)));
            assert!(resp.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none(), "origin {blocked:?} should not receive ACAO");
        }

        let resp = respond(
            StatusCode::OK,
            "text/plain",
            b"hi".to_vec(),
            allowed_origin(&req_with_origin(Some("tauri://localhost"))),
        );
        assert_eq!(
            resp.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).unwrap(),
            "tauri://localhost"
        );
    }
}
