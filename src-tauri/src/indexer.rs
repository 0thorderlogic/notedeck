//! Text extraction and background full-text indexing.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::Path;

use walkdir::WalkDir;

use crate::db;
use crate::library::{is_hidden, kind_of, stamp};
use crate::state::{to_rel, Db};

const MAX_TEXT: usize = 2_000_000; // chars stored per file
const MAX_PDF_BYTES: u64 = 60 * 1024 * 1024;

/// Full scan: index new/changed files and drop entries for deleted ones.
pub fn index_root(root: &Path, db: &Db) {
    let known: HashSet<String> = {
        let conn = db.lock().unwrap_or_else(|e| e.into_inner());
        db::all_indexed_paths(&conn).unwrap_or_default().into_iter().collect()
    };
    let mut seen = HashSet::new();
    let walker = WalkDir::new(root).follow_links(false).into_iter().filter_entry(|e| {
        e.depth() == 0 || !is_hidden(&e.file_name().to_string_lossy())
    });
    for entry in walker.filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let Some(rel) = to_rel(root, entry.path()) else { continue };
        seen.insert(rel.clone());
        index_file(root, db, entry.path());
    }
    let conn = db.lock().unwrap_or_else(|e| e.into_inner());
    for gone in known.difference(&seen) {
        let _ = db::remove_index(&conn, gone);
    }
}

/// Index one file if it changed since it was last indexed.
pub fn index_file(root: &Path, db: &Db, abs: &Path) {
    let Some(rel) = to_rel(root, abs) else { return };
    let Some((mtime, size)) = stamp(abs) else { return };
    {
        let conn = db.lock().unwrap_or_else(|e| e.into_inner());
        if db::file_stamp(&conn, &rel) == Some((mtime, size)) {
            return;
        }
    }
    // Extract outside the lock: it can be slow for big PDFs.
    let body = extract_text(abs);
    let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let conn = db.lock().unwrap_or_else(|e| e.into_inner());
    let _ = db::upsert_file(&conn, &rel, mtime, size, &name, &body);
}

fn is_docx_text_part(name: &str) -> bool {
    name == "word/document.xml"
        || name == "word/footnotes.xml"
        || (name.starts_with("word/header") && name.ends_with(".xml"))
        || (name.starts_with("word/footer") && name.ends_with(".xml"))
}

fn is_pptx_text_part(name: &str) -> bool {
    (name.starts_with("ppt/slides/slide") && name.ends_with(".xml"))
        || (name.starts_with("ppt/notesSlides/notesSlide") && name.ends_with(".xml"))
}

pub fn extract_text(path: &Path) -> String {
    let text = match kind_of(path) {
        "markdown" | "text" | "latex" => read_string(path),
        "html" => strip_html(&read_string(path)),
        "pdf" => pdf_text(path),
        "docx" => zip_xml_text(path, is_docx_text_part),
        "pptx" => zip_xml_text(path, is_pptx_text_part),
        "office" => {
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ext == "odt" || ext == "odp" {
                zip_xml_text(path, |n| n == "content.xml")
            } else {
                String::new()
            }
        }
        "sheet" => sheet_text(path),
        _ => String::new(),
    };
    truncate(text)
}

fn truncate(mut s: String) -> String {
    if s.len() > MAX_TEXT {
        let mut cut = MAX_TEXT;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
    s
}

fn read_string(path: &Path) -> String {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

/// Very small HTML-to-text: drops tags, <script>/<style> content and decodes common entities.
pub fn strip_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            for skip in ["script", "style", "head"] {
                let after = lower.as_bytes().get(i + 1 + skip.len()).copied().unwrap_or(b'>');
                if lower[i + 1..].starts_with(skip) && !after.is_ascii_alphanumeric() {
                    let end_tag = format!("</{skip}");
                    if let Some(end) = lower[i..].find(&end_tag) {
                        i += end;
                    }
                    break;
                }
            }
            match html[i..].find('>') {
                Some(end) => {
                    i += end + 1;
                    out.push(' ');
                }
                None => break,
            }
        } else {
            let next = html[i..].find('<').map(|n| i + n).unwrap_or(bytes.len());
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    // Keep the <title> text too.
    let title = lower
        .find("<title")
        .and_then(|s| lower[s..].find('>').map(|e| s + e + 1))
        .and_then(|s| lower[s..].find("</title").map(|e| html[s..s + e].to_string()))
        .unwrap_or_default();
    collapse_ws(&decode_entities(&format!("{title} {out}")))
}

fn decode_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars() {
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out.trim_end().to_string()
}

fn pdf_text(path: &Path) -> String {
    if fs::metadata(path).map(|m| m.len()).unwrap_or(0) > MAX_PDF_BYTES {
        return String::new();
    }
    let p = path.to_path_buf();
    // pdf-extract can panic on unusual files; never let that take down the app.
    std::panic::catch_unwind(move || pdf_extract::extract_text(&p).unwrap_or_default())
        .map(|s| collapse_ws(&s))
        .unwrap_or_default()
}

/// Concatenate the text of XML parts inside an Office (zip) document.
fn zip_xml_text(path: &Path, want: impl Fn(&str) -> bool) -> String {
    let Ok(file) = fs::File::open(path) else { return String::new() };
    zip_xml_text_from_reader(file, want)
}

fn zip_xml_text_from_reader<R: Read + std::io::Seek>(reader: R, want: impl Fn(&str) -> bool) -> String {
    let Ok(mut zip) = zip::ZipArchive::new(reader) else { return String::new() };
    let mut names: Vec<String> = zip.file_names().filter(|n| want(n)).map(String::from).collect();
    // body / slides first, then headers, footers, footnotes / notes; slide2 before slide10
    names.sort_by_key(|n| {
        let group = if n == "word/document.xml" || n.starts_with("ppt/slides/") {
            0u8
        } else if n.starts_with("word/header") {
            1u8
        } else if n.starts_with("word/footer") {
            2u8
        } else {
            3u8
        };
        let digits: String = n.chars().filter(|c| c.is_ascii_digit()).collect();
        (group, digits.parse::<u64>().unwrap_or(0), n.clone())
    });
    let mut out = String::new();
    for name in names {
        let Ok(mut f) = zip.by_name(&name) else { continue };
        let mut xml = String::new();
        if f.read_to_string(&mut xml).is_ok() {
            out.push_str(&xml_text(&xml));
            out.push(' ');
        }
        if out.len() > MAX_TEXT {
            break;
        }
    }
    collapse_ws(&out)
}

/// Text content of an XML document; paragraph ends become spaces.
fn xml_text(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() / 4);
    let mut in_tag = false;
    let mut tag = String::new();
    for c in xml.chars() {
        match (in_tag, c) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (false, _) => out.push(c),
            (true, '>') => {
                in_tag = false;
                // paragraph / line / tab / cell boundaries
                let t = tag.trim_start_matches('/');
                if t.starts_with("w:p")
                    || t.starts_with("a:p")
                    || t.starts_with("text:p")
                    || t.starts_with("text:h")
                    || t.starts_with("w:tab")
                    || t.starts_with("w:br")
                    || t.starts_with("a:br")
                {
                    out.push(' ');
                }
            }
            (true, _) => {
                if tag.len() < 16 {
                    tag.push(c)
                }
            }
        }
    }
    decode_entities(&out)
}

fn sheet_text(path: &Path) -> String {
    use calamine::{open_workbook_auto, Reader};
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "csv" || ext == "tsv" {
        return read_string(path);
    }
    let Ok(mut wb) = open_workbook_auto(path) else { return String::new() };
    let mut out = String::new();
    for name in wb.sheet_names().to_owned() {
        out.push_str(&name);
        out.push(' ');
        if let Ok(range) = wb.worksheet_range(&name) {
            for row in range.rows() {
                for cell in row {
                    let s = cell.to_string();
                    if !s.is_empty() {
                        out.push_str(&s);
                        out.push(' ');
                    }
                }
                if out.len() > MAX_TEXT {
                    return out;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn make_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut w = ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default();
            for (name, body) in entries {
                w.start_file(*name, opts).unwrap();
                w.write_all(body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        buf
    }

    #[test]
    fn docx_indexes_headers_footers_and_footnotes() {
        let bytes = make_zip(&[
            ("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>Body text</w:t></w:r></w:p></w:body></w:document>"),
            ("word/header1.xml", "<w:hdr><w:p><w:r><w:t>Header alpha</w:t></w:r></w:p></w:hdr>"),
            ("word/footer2.xml", "<w:ftr><w:p><w:r><w:t>Footer beta</w:t></w:r></w:p></w:ftr>"),
            ("word/footnotes.xml", "<w:footnotes><w:footnote><w:p><w:r><w:t>Footnote gamma</w:t></w:r></w:p></w:footnote></w:footnotes>"),
            ("word/styles.xml", "<w:styles><w:t>Ignored style</w:t></w:styles>"),
        ]);
        let extracted = zip_xml_text_from_reader(Cursor::new(bytes), is_docx_text_part);
        assert!(extracted.contains("Body text"), "missing body: {extracted}");
        assert!(extracted.contains("Header alpha"), "missing header: {extracted}");
        assert!(extracted.contains("Footer beta"), "missing footer: {extracted}");
        assert!(extracted.contains("Footnote gamma"), "missing footnote: {extracted}");
        assert!(!extracted.contains("Ignored style"), "unexpected styles text: {extracted}");
        assert!(extracted.find("Body text").unwrap() < extracted.find("Header alpha").unwrap());
    }

    #[test]
    fn pptx_indexes_slides_and_speaker_notes() {
        let bytes = make_zip(&[
            ("ppt/slides/slide10.xml", "<p:sld><a:p><a:r><a:t>Slide ten</a:t></a:r></a:p></p:sld>"),
            ("ppt/slides/slide2.xml", "<p:sld><a:p><a:r><a:t>Slide two</a:t></a:r></a:p></p:sld>"),
            ("ppt/notesSlides/notesSlide2.xml", "<p:notes><a:p><a:r><a:t>Speaker note two</a:t></a:r></a:p></p:notes>"),
            ("ppt/notesSlides/notesSlide10.xml", "<p:notes><a:p><a:r><a:t>Speaker note ten</a:t></a:r></a:p></p:notes>"),
            ("ppt/theme/theme1.xml", "<a:theme>Ignored theme</a:theme>"),
        ]);
        let extracted = zip_xml_text_from_reader(Cursor::new(bytes), is_pptx_text_part);
        assert!(extracted.contains("Slide two"), "missing slide2: {extracted}");
        assert!(extracted.contains("Slide ten"), "missing slide10: {extracted}");
        assert!(extracted.contains("Speaker note two"), "missing note2: {extracted}");
        assert!(extracted.contains("Speaker note ten"), "missing note10: {extracted}");
        assert!(!extracted.contains("Ignored theme"), "unexpected theme text: {extracted}");
        assert!(extracted.find("Slide two").unwrap() < extracted.find("Slide ten").unwrap());
        assert!(extracted.find("Speaker note two").unwrap() < extracted.find("Speaker note ten").unwrap());
    }
}
