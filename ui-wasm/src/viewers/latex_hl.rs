//! LaTeX syntax highlighting for the editor overlay (ui/latex.js `highlightLine`,
//! `createHighlighter`). OWNER: pdf-latex agent.
//!
//! The tokenizer is a hand-written equivalent of the JS regex
//! `(%.*$)|(\\(?:begin|end)\s*\{[^}]*\})|(\\[a-zA-Z@]+\*?)|(\\.)|(\$\$|\$)|([{}[\]])|([^%\\${}[\]]+)`.

use std::collections::HashSet;

use web_sys::{Document, Element};

use crate::util::esc;

fn is_math_env(name: &str) -> bool {
    let base = name.strip_suffix('*').unwrap_or(name);
    matches!(base, "equation" | "align" | "gather" | "multline" | "eqnarray" | "displaymath" | "math" | "flalign" | "alignat")
}

/// JS `.` does not match line terminators.
fn is_lt(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn is_text_char(c: char) -> bool {
    !matches!(c, '%' | '\\' | '$' | '{' | '}' | '[' | ']')
}

/// `\begin{name}` / `\end{name}` starting at `i` (which holds the backslash): (is_begin, name, end index).
fn parse_env(b: &[char], i: usize) -> Option<(bool, String, usize)> {
    let rest = &b[i + 1..];
    let (begin, kw) = if rest.starts_with(&['b', 'e', 'g', 'i', 'n']) {
        (true, 5)
    } else if rest.starts_with(&['e', 'n', 'd']) {
        (false, 3)
    } else {
        return None;
    };
    let mut j = i + 1 + kw;
    while j < b.len() && b[j].is_whitespace() {
        j += 1;
    }
    if b.get(j) != Some(&'{') {
        return None;
    }
    j += 1;
    let name_start = j;
    while j < b.len() && b[j] != '}' {
        j += 1;
    }
    if j >= b.len() {
        return None;
    }
    Some((begin, b[name_start..j].iter().collect(), j + 1))
}

/// Highlight one line of LaTeX. `math` is the closing delimiter while inside math
/// ("$", "$$", "\\)", "\\]" or "env:<name>"), carried from line to line.
pub fn highlight_line(line: &str, math: Option<String>) -> (String, Option<String>) {
    let b: Vec<char> = line.chars().collect();
    let n = b.len();
    let mut math = math;
    let mut html = String::with_capacity(line.len() * 2);
    let mut i = 0;
    while i < n {
        let c = b[i];
        let mc = if math.is_some() { " m" } else { "" };
        match c {
            '%' => {
                let mut j = i;
                while j < n && !is_lt(b[j]) {
                    j += 1;
                }
                let s: String = b[i..j].iter().collect();
                html.push_str(&format!("<span class=\"c\">{}</span>", esc(&s)));
                i = j;
            }
            '\\' => {
                if let Some((begin, name, end)) = parse_env(&b, i) {
                    html.push_str(&format!(
                        "<span class=\"k\">\\{}</span><span class=\"b\">{{</span><span class=\"e\">{}</span><span class=\"b\">}}</span>",
                        if begin { "begin" } else { "end" },
                        esc(&name)
                    ));
                    if is_math_env(&name) {
                        let tag = format!("env:{name}");
                        if begin {
                            math = Some(tag);
                        } else if math.as_deref() == Some(tag.as_str()) {
                            math = None;
                        }
                    }
                    i = end;
                } else if i + 1 < n && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == '@') {
                    let mut j = i + 1;
                    while j < n && (b[j].is_ascii_alphabetic() || b[j] == '@') {
                        j += 1;
                    }
                    if j < n && b[j] == '*' {
                        j += 1;
                    }
                    let s: String = b[i..j].iter().collect();
                    html.push_str(&format!("<span class=\"k{mc}\">{}</span>", esc(&s)));
                    i = j;
                } else if i + 1 < n && !is_lt(b[i + 1]) {
                    let s: String = b[i..i + 2].iter().collect();
                    match s.as_str() {
                        "\\(" | "\\[" => {
                            html.push_str(&format!("<span class=\"d\">{}</span>", esc(&s)));
                            if math.is_none() {
                                math = Some(if s == "\\(" { "\\)".into() } else { "\\]".into() });
                            }
                        }
                        "\\)" | "\\]" => {
                            html.push_str(&format!("<span class=\"d\">{}</span>", esc(&s)));
                            if math.as_deref() == Some(s.as_str()) {
                                math = None;
                            }
                        }
                        _ => html.push_str(&format!("<span class=\"k{mc}\">{}</span>", esc(&s))),
                    }
                    i += 2;
                } else {
                    // A lone backslash at the end of the line matches nothing (the JS regex skips it).
                    i += 1;
                }
            }
            '$' => {
                let d = if i + 1 < n && b[i + 1] == '$' { "$$" } else { "$" };
                html.push_str(&format!("<span class=\"d\">{d}</span>"));
                match math.as_deref() {
                    None => math = Some(d.to_string()),
                    Some(m) if m == d => math = None,
                    _ => {}
                }
                i += d.len();
            }
            '{' | '}' | '[' | ']' => {
                html.push_str(&format!("<span class=\"b{mc}\">{c}</span>"));
                i += 1;
            }
            _ => {
                let mut j = i;
                while j < n && is_text_char(b[j]) {
                    j += 1;
                }
                let s: String = b[i..j].iter().collect();
                if math.is_some() {
                    html.push_str(&format!("<span class=\"m\">{}</span>", esc(&s)));
                } else {
                    html.push_str(&esc(&s));
                }
                i = j;
            }
        }
    }
    (html, math)
}

struct Rec {
    text: String,
    /// Math state at the start of the line, once known.
    start: Option<String>,
    end: Option<String>,
    done: bool,
    el: Element,
}

/// Incremental highlighter for the overlay: one block per source line. On each update only
/// lines that changed are re-rendered, plus following lines while the math state at their
/// start differs, so typing cost doesn't grow with the size of the file.
pub struct Highlighter {
    doc: Document,
    host: Element,
    filler: Element,
    lines: Vec<Rec>,
    errors: HashSet<u32>,
}

impl Highlighter {
    pub fn new(host: Element) -> Self {
        let doc = web_sys::window().and_then(|w| w.document()).expect("document");
        let filler = doc.create_element("div").expect("div");
        filler.set_class_name("ln filler");
        filler.set_text_content(Some(" ")); // room for the textarea's last line
        host.replace_children_with_node_1(&filler);
        Highlighter { doc, host, filler, lines: Vec::new(), errors: HashSet::new() }
    }

    fn render(errors: &HashSet<u32>, rec: &mut Rec, i: usize) {
        let (html, math) = highlight_line(&rec.text, rec.start.clone());
        rec.end = math;
        rec.el.set_inner_html(&html);
        let _ = rec.el.class_list().toggle_with_force("err", errors.contains(&(i as u32 + 1)));
    }

    pub fn update(&mut self, text: &str) {
        let next: Vec<&str> = text.split('\n').collect();
        let mut p = 0;
        while p < self.lines.len() && p < next.len() && self.lines[p].text == next[p] {
            p += 1;
        }
        let mut sfx = 0;
        while sfx < self.lines.len() - p
            && sfx < next.len() - p
            && self.lines[self.lines.len() - 1 - sfx].text == next[next.len() - 1 - sfx]
        {
            sfx += 1;
        }
        let added: Vec<Rec> = next[p..next.len() - sfx]
            .iter()
            .map(|t| {
                let el = self.doc.create_element("div").expect("div");
                el.set_class_name("ln");
                Rec { text: (*t).to_string(), start: None, end: None, done: false, el }
            })
            .collect();
        let added_len = added.len();
        let frag = self.doc.create_document_fragment();
        for r in &added {
            let _ = frag.append_child(&r.el);
        }
        let remove_to = self.lines.len() - sfx;
        for r in self.lines.splice(p..remove_to, added) {
            r.el.remove();
        }
        let before = self.lines.get(p + added_len).map(|r| r.el.clone()).unwrap_or_else(|| self.filler.clone());
        let _ = self.host.insert_before(&frag, Some(&before));
        // Re-highlight the new lines and ripple the math state forward as needed.
        for i in p..self.lines.len() {
            let start = if i > 0 { self.lines[i - 1].end.clone() } else { None };
            let r = &mut self.lines[i];
            // Past the edited lines, stop once a line starts in the same state as before.
            if i >= p + added_len && r.done && r.start == start {
                break;
            }
            r.start = start;
            Self::render(&self.errors, r, i);
            r.done = true;
        }
    }

    pub fn set_errors(&mut self, set: HashSet<u32>) {
        self.errors = set;
        for (i, r) in self.lines.iter().enumerate() {
            let _ = r.el.class_list().toggle_with_force("err", self.errors.contains(&(i as u32 + 1)));
        }
    }

    /// Element of 1-based `line`, for scrolling.
    pub fn line_el(&self, line: u32) -> Option<Element> {
        self.lines.get((line as usize).checked_sub(1)?).map(|r| r.el.clone())
    }

    /// The overlay's block container (for geometry measurements).
    pub fn host(&self) -> &Element {
        &self.host
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hl(s: &str) -> String {
        highlight_line(s, None).0
    }

    #[test]
    fn commands_comments_braces() {
        assert_eq!(hl("\\textbf{a} % hi"), "<span class=\"k\">\\textbf</span><span class=\"b\">{</span>a<span class=\"b\">}</span> <span class=\"c\">% hi</span>");
    }

    #[test]
    fn environments_and_math_state() {
        let (h, m) = highlight_line("\\begin{equation}", None);
        assert_eq!(m.as_deref(), Some("env:equation"));
        assert!(h.contains("<span class=\"e\">equation</span>"));
        let (h2, m2) = highlight_line("x^2 + \\alpha", m);
        assert_eq!(m2.as_deref(), Some("env:equation"));
        assert_eq!(h2, "<span class=\"m\">x^2 + </span><span class=\"k m\">\\alpha</span>");
        let (_, m3) = highlight_line("\\end{equation}", m2);
        assert_eq!(m3, None);
    }

    #[test]
    fn dollars_and_display_math() {
        let (h, m) = highlight_line("a $x$ b", None);
        assert_eq!(m, None);
        assert_eq!(h, "a <span class=\"d\">$</span><span class=\"m\">x</span><span class=\"d\">$</span> b");
        let (_, m) = highlight_line("$$ x", None);
        assert_eq!(m.as_deref(), Some("$$"));
        let (_, m) = highlight_line("\\[ x", None);
        assert_eq!(m.as_deref(), Some("\\]"));
    }

    #[test]
    fn escapes_html_and_special_chars() {
        assert_eq!(hl("a < b \\% c"), "a &lt; b <span class=\"k\">\\%</span> c");
        assert_eq!(hl("\\\\"), "<span class=\"k\">\\\\</span>");
        // A trailing lone backslash is dropped, like the JS regex does.
        assert_eq!(hl("ab\\"), "ab");
    }

    #[test]
    fn begin_without_closing_brace_is_a_plain_command() {
        assert_eq!(hl("\\begin{x"), "<span class=\"k\">\\begin</span><span class=\"b\">{</span>x");
    }
}
