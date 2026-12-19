//! Port of `ui/util.js`: notefile URLs, escaping, small path helpers and the icon set.

use wasm_bindgen::JsValue;

/// Lucide-style icon paths (MIT), generated from `ui/util.js` so both UIs draw the same icons.
pub fn icon_paths(name: &str) -> &'static str {
    match name {
        "folder" => r##"<path d="M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.7-.9L9.6 3.9A2 2 0 0 0 7.9 3H4a2 2 0 0 0-2 2v13c0 1.1.9 2 2 2Z"/>"##,
        "folderOpen" => r##"<path d="m6 14 1.5-2.9A2 2 0 0 1 9.2 10H20a2 2 0 0 1 1.9 2.5l-1.5 6a2 2 0 0 1-1.9 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.7.9l.8 1.2a2 2 0 0 0 1.7.9H18a2 2 0 0 1 2 2v2"/>"##,
        "file" => r##"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>"##,
        "text" => r##"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M16 13H8M16 17H8M10 9H8"/>"##,
        "code" => r##"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="m10 13-2 2 2 2M14 17l2-2-2-2"/>"##,
        "tex" => r##"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M8 12h3M9.5 12v5M12.5 14.5l3 3M15.5 14.5l-3 3"/>"##,
        "md" => r##"<rect x="2" y="5" width="20" height="14" rx="2"/><path d="M6 15V9l2.5 3L11 9v6M15 9v6m0 0-2-2m2 2 2-2"/>"##,
        "pdf" => r##"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M8 17v-4h1.2a1.2 1.2 0 0 1 0 2.4H8M13 13v4h.8a2 2 0 0 0 0-4Z"/>"##,
        "sheet" => r##"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M3 9h18M3 15h18M9 3v18M15 3v18"/>"##,
        "slides" => r##"<rect x="2" y="3" width="20" height="14" rx="2"/><path d="M8 21h8M12 17v4"/>"##,
        "doc" => r##"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="m8 12 1.2 5 1.8-4 1.8 4 1.2-5"/>"##,
        "image" => r##"<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.1-3.1a2 2 0 0 0-2.8 0L6 21"/>"##,
        "star" => r##"<path d="M12 2l3.1 6.3 6.9 1-5 4.9 1.2 6.8L12 17.8 5.8 21l1.2-6.8-5-4.9 6.9-1Z"/>"##,
        "search" => r##"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>"##,
        "plus" => r##"<path d="M12 5v14M5 12h14"/>"##,
        "settings" => r##"<path d="M12.2 2h-.4a2 2 0 0 0-2 2v.2a2 2 0 0 1-1 1.7l-.4.3a2 2 0 0 1-2 0l-.2-.1a2 2 0 0 0-2.7.7l-.2.4a2 2 0 0 0 .7 2.7l.2.1a2 2 0 0 1 1 1.7v.5a2 2 0 0 1-1 1.8l-.2.1a2 2 0 0 0-.7 2.7l.2.4a2 2 0 0 0 2.7.7l.2-.1a2 2 0 0 1 2 0l.4.3a2 2 0 0 1 1 1.7v.2a2 2 0 0 0 2 2h.4a2 2 0 0 0 2-2v-.2a2 2 0 0 1 1-1.7l.4-.3a2 2 0 0 1 2 0l.2.1a2 2 0 0 0 2.7-.7l.2-.4a2 2 0 0 0-.7-2.7l-.2-.1a2 2 0 0 1-1-1.8v-.4a2 2 0 0 1 1-1.8l.2-.1a2 2 0 0 0 .7-2.7l-.2-.4a2 2 0 0 0-2.7-.7l-.2.1a2 2 0 0 1-2 0l-.4-.3a2 2 0 0 1-1-1.7V4a2 2 0 0 0-2-2Z"/><circle cx="12" cy="12" r="3"/>"##,
        "edit" => r##"<path d="M12 20h9"/><path d="M16.4 3.6a2.1 2.1 0 1 1 3 3L7 19l-4 1 1-4Z"/>"##,
        "eye" => r##"<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/>"##,
        "save" => r##"<path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2Z"/><path d="M17 21v-8H7v8M7 3v5h8"/>"##,
        "external" => r##"<path d="M15 3h6v6M10 14 21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>"##,
        "more" => r##"<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>"##,
        "chevron" => r##"<path d="m9 18 6-6-6-6"/>"##,
        "tag" => r##"<path d="M12.6 2.6A2 2 0 0 0 11.2 2H4a2 2 0 0 0-2 2v7.2a2 2 0 0 0 .6 1.4l8.7 8.7a2.4 2.4 0 0 0 3.4 0l6.6-6.6a2.4 2.4 0 0 0 0-3.4Z"/><circle cx="7.5" cy="7.5" r=".5"/>"##,
        "trash" => r##"<path d="M3 6h18M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>"##,
        "x" => r##"<path d="M18 6 6 18M6 6l12 12"/>"##,
        "refresh" => r##"<path d="M3 12a9 9 0 0 1 9-9 9.8 9.8 0 0 1 6.7 2.7L21 8M21 3v5h-5M21 12a9 9 0 0 1-9 9 9.8 9.8 0 0 1-6.7-2.7L3 16M8 16H3v5"/>"##,
        "import" => r##"<path d="M12 3v12M8 11l4 4 4-4"/><path d="M8 5H4a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2h-4"/>"##,
        "library" => r##"<path d="m16 6 4 14M12 6v14M8 8v12M4 4v16"/>"##,
        "clock" => r##"<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>"##,
        "zoomIn" => r##"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3M11 8v6M8 11h6"/>"##,
        "zoomOut" => r##"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3M8 11h6"/>"##,
        "expand" => r##"<path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7"/>"##,
        "bold" => r##"<path d="M6 12h9a4 4 0 0 1 0 8H6V4h8a4 4 0 0 1 0 8"/>"##,
        "italic" => r##"<path d="M19 4h-9M14 20H5M15 4 9 20"/>"##,
        "heading" => r##"<path d="M6 12h12M6 20V4M18 20V4"/>"##,
        "link" => r##"<path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7"/>"##,
        "list" => r##"<path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01"/>"##,
        "check" => r##"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="m9 12 2 2 4-4"/>"##,
        "quote" => r##"<path d="M3 21c3 0 7-1 7-8V5c0-1.3-.8-2-2-2H4c-1.3 0-2 .8-2 2v6c0 1.2.8 2 2 2h3c0 4-3 6-4 6Zm12 0c3 0 7-1 7-8V5c0-1.3-.8-2-2-2h-4c-1.3 0-2 .8-2 2v6c0 1.2.8 2 2 2h3c0 4-3 6-4 6Z"/>"##,
        "split" => r##"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M12 3v18"/>"##,
        "arrowLeft" => r##"<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>"##,
        "arrowRight" => r##"<path d="M5 12h14"/><path d="m12 5 7 7-7 7"/>"##,
        "panelLeft" => r##"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M9 3v18"/>"##,
        "panelRight" => r##"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M15 3v18"/>"##,
        "note" => r##"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"/><path d="M14 2v6h6"/><path d="M8 13h8M8 17h5"/>"##,
        "outline" => r##"<path d="M3 6h18M7 12h14M7 18h10"/>"##,
        "chevronUp" => r##"<path d="m18 15-6-6-6 6"/>"##,
        "chevronDown" => r##"<path d="m6 9 6 6 6-6"/>"##,
        "sync" => r##"<path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16"/><path d="M16 16h5v5"/>"##,
        "sortAsc" => r##"<path d="m18 15-6-6-6 6"/>"##,
        "sortDesc" => r##"<path d="m6 9 6 6 6-6"/>"##,
        _ => icon_paths("file"),
    }
}

/// `<svg class="ic …">` markup for an icon, as `util.js::icon` builds it.
pub fn icon(name: &str, cls: &str) -> String {
    format!(
        r#"<svg class="ic {cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
        icon_paths(name)
    )
}

/// Icon for a file kind (`library::kind_of`, or "folder").
pub fn kind_icon(kind: &str, open: bool) -> String {
    let name = match kind {
        "folder" if open => "folderOpen",
        "folder" => "folder",
        "html" => "code",
        "markdown" => "md",
        "pdf" => "pdf",
        "latex" => "tex",
        "docx" | "office" => "doc",
        "sheet" => "sheet",
        "pptx" => "slides",
        "image" => "image",
        "text" => "text",
        _ => "file",
    };
    icon(name, &format!("k-{kind}"))
}

fn is_windows() -> bool {
    web_sys::window()
        .and_then(|w| w.navigator().user_agent().ok())
        .is_some_and(|ua| ua.contains("Windows"))
}

/// Base URL of the notefile protocol (same rule as `util.js` and `protocol::NOTEFILE_BASE`).
pub fn notefile_base() -> &'static str {
    if is_windows() { "http://notefile.localhost/" } else { "notefile://localhost/" }
}

/// URL of a library file served by the notefile protocol.
pub fn file_url(root: u32, path: &str, query: &str) -> String {
    let enc: Vec<String> = path.split('/').map(|s| String::from(js_sys::encode_uri_component(s))).collect();
    let q = if query.is_empty() { String::new() } else { format!("?{query}") };
    format!("{}{root}/{}{q}", notefile_base(), enc.join("/"))
}

/// HTML-escape like `util.js::esc`.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

pub fn base_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

pub fn parent_path(p: &str) -> &str {
    p.rsplit_once('/').map_or("", |(d, _)| d)
}

pub fn ext_of(p: &str) -> String {
    base_name(p).rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// `localStorage` get/set (shared keys with the JS UI, e.g. "expanded").
pub fn storage_get(k: &str) -> Option<String> {
    web_sys::window()?.local_storage().ok()??.get_item(k).ok()?
}

pub fn storage_set(k: &str, v: &str) {
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.set_item(k, v);
    }
}

pub fn log(msg: &str) {
    web_sys::console::log_1(&JsValue::from_str(msg));
}
