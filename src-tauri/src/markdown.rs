//! Markdown rendering (CommonMark + GitHub extensions) via comrak.

use comrak::{markdown_to_html, Options};

pub fn render(text: &str) -> String {
    let mut o = Options::default();
    o.extension.strikethrough = true;
    o.extension.table = true;
    o.extension.autolink = true;
    o.extension.tasklist = true;
    o.extension.footnotes = true;
    o.extension.superscript = true;
    o.extension.header_ids = Some(String::new());
    o.extension.front_matter_delimiter = Some("---".into());
    o.parse.smart = true;
    // Raw HTML is allowed: notes are shown in a sandboxed frame.
    o.render.unsafe_ = true;
    markdown_to_html(text, &o)
}

pub const PAGE_CSS: &str = r#"
:root { color-scheme: light dark; --fg:#1f2328; --bg:#ffffff; --muted:#656d76; --border:#d0d7de; --code:#f6f8fa; --link:#0969da; }
html[data-theme=dark] { --fg:#e6edf3; --bg:#16181d; --muted:#9198a1; --border:#3d444d; --code:#22262e; --link:#4493f8; }
html { background: var(--bg); }
body { color: var(--fg); background: var(--bg); font: 16px/1.65 system-ui, -apple-system, "Segoe UI", Ubuntu, Cantarell, sans-serif;
       max-width: 860px; margin: 0 auto; padding: 2rem 2.2rem 4rem; word-wrap: break-word; }
h1,h2,h3,h4 { line-height: 1.25; margin: 1.6em 0 .6em; }
h1 { font-size: 2em; border-bottom: 1px solid var(--border); padding-bottom: .3em; margin-top: .4em; }
h2 { font-size: 1.5em; border-bottom: 1px solid var(--border); padding-bottom: .3em; }
a { color: var(--link); }
code, pre { font-family: ui-monospace, "JetBrains Mono", "Cascadia Code", "DejaVu Sans Mono", monospace; font-size: .9em; }
code { background: var(--code); padding: .15em .35em; border-radius: 5px; }
pre { background: var(--code); padding: 1em; border-radius: 8px; overflow: auto; }
pre code { background: none; padding: 0; }
blockquote { margin: 0; padding: 0 1em; color: var(--muted); border-left: .25em solid var(--border); }
table { border-collapse: collapse; display: block; overflow: auto; }
th, td { border: 1px solid var(--border); padding: 6px 13px; }
tr:nth-child(2n) { background: var(--code); }
img { max-width: 100%; }
hr { border: 0; border-top: 1px solid var(--border); margin: 2em 0; }
ul.contains-task-list, li:has(> input[type=checkbox]) { list-style: none; }
ul:has(> li > input[type=checkbox]) { padding-left: 1.2em; }
li input[type=checkbox] { appearance: none; width: 1em; height: 1em; margin: 0 .45em 0 -1.3em; vertical-align: -.15em;
  border: 1.5px solid var(--muted); border-radius: 4px; background: var(--bg); }
li input[type=checkbox]:checked { background: var(--link) url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'%3E%3Cpath d='M3.5 8.5l3 3 6-6.5' stroke='white' stroke-width='2.2' fill='none' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E") center/100% no-repeat; border-color: var(--link); }
"#;

pub fn page(body_html: &str, theme: &str, base: Option<&str>) -> String {
    let base_tag = base.map(|b| format!("<base href=\"{b}\">")).unwrap_or_default();
    let theme = if theme == "dark" { "dark" } else { "light" };
    format!(
        "<!DOCTYPE html><html data-theme=\"{theme}\"><head><meta charset=\"utf-8\">{base_tag}<style>{PAGE_CSS}</style></head><body>{body_html}</body></html>"
    )
}
