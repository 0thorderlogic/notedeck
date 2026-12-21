//! `notefile://` URI scheme. Serves files from a library root so HTML notes
//! can load their relative CSS, images and scripts.
//!
//! URL shape: `notefile://localhost/<rootId>/<relative/path>` on Linux/macOS,
//! `http://notefile.localhost/<rootId>/<relative/path>` on Windows.
//! Add `?render=md&theme=dark` to get a Markdown file rendered as HTML.
//!
//! Two internal routes support the note preview frames:
//! - `/__nd/frame-bridge.js` serves the preview bridge script.
//! - `/__nd/vendor/katex/{katex.min.js,katex.inline.css}` serve KaTeX for Markdown math.
//! - `/__preview/<token>` serves HTML the UI staged with `set_preview`.
//! - `/__docx/<token>/<zip entry>` serves an image of a Word document rendered by `render_docx`;
//!   only entries that document's HTML references are served ([`DocMediaStore`]).
//!
//! HTML responses carry their own CSP ([`NOTE_CSP`]). Notes are shown in
//! sandboxed frames loaded from this scheme rather than `srcdoc`, because a
//! `srcdoc` frame inherits the app's strict CSP, which blocks the note's own
//! scripts and `notefile:` stylesheets.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;

use percent_encoding::percent_decode_str;
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager};

use crate::{docx, markdown};
use crate::state::AppState;

const ALLOWED_ORIGINS: &[&str] = &[
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
];

/// Policy for note documents. Notes may use inline scripts, styles and web
/// resources, as before the app CSP existed. `*` does not match the `ipc:`
/// scheme, so note scripts cannot reach the Tauri IPC endpoint on Linux/macOS.
pub const NOTE_CSP: &str = "default-src * notefile: http://notefile.localhost data: blob: 'unsafe-inline' 'unsafe-eval'";

const FRAME_BRIDGE_JS: &str = include_str!("../../ui/frame-bridge.js");

/// Files under `/__nd/vendor/katex/` that note pages may load.
const KATEX_FILES: &[&str] = &["katex.min.js", "katex.inline.css"];

/// Most staged previews kept at once; older ones are evicted first.
const MAX_PREVIEWS: usize = 24;
const MAX_PREVIEW_BYTES: usize = 32 * 1024 * 1024;

/// HTML documents staged by the UI for preview frames, keyed by frame token.
#[derive(Default)]
pub struct PreviewStore {
    inner: Mutex<PreviewInner>,
}

#[derive(Default)]
struct PreviewInner {
    docs: HashMap<String, String>,
    order: VecDeque<String>,
}

pub fn valid_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 64
        && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl PreviewStore {
    pub fn set(&self, token: String, html: String) -> Result<(), String> {
        if !valid_token(&token) {
            return Err("invalid preview token".into());
        }
        if html.len() > MAX_PREVIEW_BYTES {
            return Err("preview too large".into());
        }
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.docs.insert(token.clone(), html).is_none() {
            g.order.push_back(token);
        }
        while g.order.len() > MAX_PREVIEWS {
            if let Some(old) = g.order.pop_front() {
                g.docs.remove(&old);
            }
        }
        Ok(())
    }

    pub fn get(&self, token: &str) -> Option<String> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.docs.get(token).cloned()
    }

    pub fn remove(&self, token: &str) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.docs.remove(token).is_some() {
            g.order.retain(|t| t != token);
        }
    }
}

/// Base URL of this protocol as the webview sees it (`ui-wasm/src/util.rs` picks the same one).
pub const NOTEFILE_BASE: &str = if cfg!(windows) { "http://notefile.localhost/" } else { "notefile://localhost/" };

/// Most rendered Word documents whose images stay servable.
const MAX_DOC_MEDIA: usize = 24;

/// Images of rendered Word documents: token -> (.docx path, zip entries its HTML uses).
/// Images are read from the .docx on request instead of being held in memory.
#[derive(Default)]
pub struct DocMediaStore {
    inner: Mutex<(HashMap<String, (PathBuf, HashSet<String>)>, VecDeque<String>)>,
}

impl DocMediaStore {
    pub fn set(&self, token: String, path: PathBuf, entries: HashSet<String>) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.0.insert(token.clone(), (path, entries)).is_none() {
            g.1.push_back(token);
        }
        while g.1.len() > MAX_DOC_MEDIA {
            if let Some(old) = g.1.pop_front() {
                g.0.remove(&old);
            }
        }
    }

    /// The .docx holding `entry`, if `token` is live and its document uses that entry.
    pub fn lookup(&self, token: &str, entry: &str) -> Option<PathBuf> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.0.get(token).filter(|(_, set)| set.contains(entry)).map(|(p, _)| p.clone())
    }

    pub fn remove(&self, token: &str) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.0.remove(token).is_some() {
            g.1.retain(|t| t != token);
        }
    }
}

fn serve_doc_media(app: &AppHandle, rest: &str, origin: Option<&'static str>) -> Response<Cow<'static, [u8]>> {
    let Some((token, entry)) = rest.split_once('/') else { return not_found("no such image", origin) };
    let path = app.try_state::<DocMediaStore>().and_then(|st| st.lookup(token, entry));
    let Some(bytes) = path.and_then(|p| docx::read_media(&p, entry)) else {
        return not_found("no such image", origin);
    };
    let mime = mime_guess::from_path(entry).first_or_octet_stream();
    // SVG is served as an image only (no CSP needed: <img> never runs its scripts).
    respond(StatusCode::OK, mime.essence_str(), bytes, origin)
}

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
    if mime.starts_with("text/html") {
        builder = builder.header(header::CONTENT_SECURITY_POLICY, NOTE_CSP);
    }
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
    let trimmed = path.trim_start_matches('/');
    if trimmed == "__nd/frame-bridge.js" {
        return respond(
            StatusCode::OK,
            "text/javascript; charset=utf-8",
            FRAME_BRIDGE_JS.as_bytes().to_vec(),
            origin,
        );
    }
    // KaTeX for math in Markdown, served from the app's embedded UI assets.
    if let Some(file) = trimmed.strip_prefix("__nd/vendor/katex/") {
        if !KATEX_FILES.contains(&file) {
            return not_found("no such file", origin);
        }
        let asset = app.asset_resolver().get(format!("vendor/katex/{file}"));
        return match asset {
            Some(a) => respond(StatusCode::OK, &a.mime_type, a.bytes.to_vec(), origin),
            None => not_found("no such file", origin),
        };
    }
    if let Some(rest) = trimmed.strip_prefix("__docx/") {
        return serve_doc_media(app, rest, origin);
    }
    if let Some(token) = trimmed.strip_prefix("__preview/") {
        let html = app.try_state::<PreviewStore>().and_then(|st| st.get(token));
        return match html {
            Some(html) => respond(StatusCode::OK, "text/html; charset=utf-8", html.into_bytes(), origin),
            None => not_found("preview expired", origin),
        };
    }
    let mut parts = trimmed.splitn(2, '/');
    let Some(root_id) = parts.next().and_then(|s| s.parse::<u32>().ok()) else {
        return not_found("bad library id", origin);
    };
    let rel = parts.next().unwrap_or("");
    let state = app.state::<AppState>();
    let query = uri.query().unwrap_or("");
    let render_md = query.split('&').any(|kv| kv == "render=md");
    let theme = if query.split('&').any(|kv| kv == "theme=dark") { "dark" } else { "light" };

    // SSH libraries: read straight from the server (this runs on its own thread).
    let (abs, bytes) = if let Some(lib) = state.remote(root_id) {
        if let Err(e) = crate::remote::rel_parts(rel) {
            return respond(StatusCode::FORBIDDEN, "text/plain", e.into_bytes(), origin);
        }
        match lib.read(rel) {
            Ok(b) => (PathBuf::from(rel), b),
            Err(_) => return not_found("file not found", origin),
        }
    } else {
        let abs = match state.resolve(root_id, rel) {
            Ok(p) => p,
            Err(e) => return respond(StatusCode::FORBIDDEN, "text/plain", e.into_bytes(), origin),
        };
        match std::fs::read(&abs) {
            Ok(b) => (abs, b),
            Err(_) => return not_found("file not found", origin),
        }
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

    #[test]
    fn html_responses_get_note_csp_without_ipc() {
        let resp = respond(StatusCode::OK, "text/html; charset=utf-8", b"<p>".to_vec(), None);
        let csp = resp.headers().get(header::CONTENT_SECURITY_POLICY).unwrap().to_str().unwrap();
        assert_eq!(csp, NOTE_CSP);
        assert!(!csp.contains("ipc"));
        let plain = respond(StatusCode::OK, "image/png", vec![], None);
        assert!(plain.headers().get(header::CONTENT_SECURITY_POLICY).is_none());
    }

    #[test]
    fn preview_store_validates_tokens_and_evicts_oldest() {
        let st = PreviewStore::default();
        assert!(st.set("bad/token".into(), "x".into()).is_err());
        assert!(st.set(String::new(), "x".into()).is_err());
        for i in 0..MAX_PREVIEWS + 3 {
            st.set(format!("nd-{i}"), format!("doc{i}")).unwrap();
        }
        assert!(st.get("nd-0").is_none());
        assert_eq!(st.get(&format!("nd-{}", MAX_PREVIEWS + 2)).as_deref(), Some(&*format!("doc{}", MAX_PREVIEWS + 2)));
        st.set("nd-5".into(), "new".into()).unwrap();
        assert_eq!(st.get("nd-5").as_deref(), Some("new"));
        st.remove("nd-5");
        assert!(st.get("nd-5").is_none());
    }

    #[test]
    fn doc_media_store_serves_only_listed_entries() {
        let st = DocMediaStore::default();
        let entries: HashSet<String> = ["word/media/a.png".to_string()].into();
        st.set("docx-1".into(), PathBuf::from("/x/a.docx"), entries.clone());
        assert_eq!(st.lookup("docx-1", "word/media/a.png"), Some(PathBuf::from("/x/a.docx")));
        assert!(st.lookup("docx-1", "word/document.xml").is_none());
        assert!(st.lookup("docx-2", "word/media/a.png").is_none());
        st.remove("docx-1");
        assert!(st.lookup("docx-1", "word/media/a.png").is_none());
        for i in 0..MAX_DOC_MEDIA + 2 {
            st.set(format!("t{i}"), PathBuf::from("/x"), entries.clone());
        }
        assert!(st.lookup("t0", "word/media/a.png").is_none());
        assert!(st.lookup(&format!("t{}", MAX_DOC_MEDIA + 1), "word/media/a.png").is_some());
    }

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
