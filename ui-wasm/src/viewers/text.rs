//! Text and code viewer/editor (viewers.js `textView`). OWNER: text-viewers agent.
//!
//! View mode: syntect-highlighted code (`highlight_code`) for code files, a plain `<pre>`
//! otherwise, with DOM find. Edit mode: a full-size textarea.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use notedeck_types::WordStats;
use serde::Serialize;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlTextAreaElement};

use super::basic::text_util::{insert_tab, read_text, word_stats, write_text, Debounce, Local};
use super::common::{DomFinder, TextareaFinder};
use super::{FindCount, LocalFuture, ViewerApi, ViewerCtx};
use crate::tauri::invoke;
use crate::util::{base_name, ext_of};

const CODE_EXTS: &[&str] = &[
    "rs", "py", "js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx", "json", "jsonc", "toml", "yaml", "yml", "xml",
    "sql", "sh", "bash", "zsh", "fish", "ps1", "bat", "cmd", "c", "h", "cpp", "cc", "cxx", "hpp", "cs", "go", "java",
    "kt", "kts", "swift", "rb", "php", "lua", "r", "scala", "zig", "nim", "ex", "exs", "erl", "hs", "ml", "clj", "dart",
    "vue", "svelte", "css", "scss", "sass", "less", "html", "htm", "svg", "ini", "cfg", "conf", "env", "cmake",
    "graphql", "proto", "diff", "patch", "tex", "vim", "awk", "sed",
];
const CODE_NAMES: &[&str] =
    &["makefile", "dockerfile", "cmakelists.txt", "cargo.lock", "gemfile", "rakefile", ".gitignore", ".env", ".editorconfig"];

fn is_code_file(path: &str) -> bool {
    CODE_EXTS.contains(&ext_of(path).as_str()) || CODE_NAMES.contains(&base_name(path).to_lowercase().as_str())
}

#[derive(Serialize)]
struct HlArgs<'a> {
    path: &'a str,
    text: &'a str,
    theme: &'a str,
}

async fn highlight(path: &str, text: &str, theme: &str) -> Result<String, String> {
    invoke("highlight_code", &HlArgs { path, text, theme }).await
}

/// Latest word stats from `word_stats`, reported through `on_stats` (viewers.js `refreshStats`).
#[derive(Clone)]
struct StatsRefresher {
    ctx: ViewerCtx,
    seq: Rc<Cell<u64>>,
    destroyed: Rc<Cell<bool>>,
}

impl StatsRefresher {
    fn refresh(&self, text: String) {
        let seq = self.seq.get() + 1;
        self.seq.set(seq);
        let me = self.clone();
        spawn_local(async move {
            if let Ok(s) = word_stats(&text, false).await {
                if seq == me.seq.get() && !me.destroyed.get() {
                    let s: WordStats = s;
                    (me.ctx.on_stats)(s);
                }
            }
        });
    }
}

#[component]
pub fn TextView(ctx: ViewerCtx) -> impl IntoView {
    if ctx.edit {
        view! { <TextEditor ctx=ctx/> }.into_any()
    } else {
        view! { <TextReader ctx=ctx/> }.into_any()
    }
}

#[component]
fn TextReader(ctx: ViewerCtx) -> impl IntoView {
    let host = NodeRef::<html::Div>::new();
    let destroyed = Rc::new(Cell::new(false));
    let path = Rc::new(RefCell::new(ctx.path.clone()));
    let text = Rc::new(RefCell::new(String::new()));
    let loaded = Rc::new(Cell::new(false));
    let last_theme = Rc::new(RefCell::new(ctx.theme.get_untracked()));
    let finder_slot: Rc<RefCell<Option<DomFinder>>> = Rc::new(RefCell::new(None));
    let render_seq = Rc::new(Cell::new(0u64));

    // viewers.js `renderView`: highlighted code, else plain text. Failures fall back to plain.
    let render = {
        let (path, text, destroyed, render_seq) = (path.clone(), text.clone(), destroyed.clone(), render_seq.clone());
        let theme_sig = ctx.theme;
        Rc::new(move |el: Element| {
            let (path, text, destroyed, render_seq) = (path.clone(), text.clone(), destroyed.clone(), render_seq.clone());
            let seq = render_seq.get() + 1;
            render_seq.set(seq);
            spawn_local(async move {
                let p = path.borrow().clone();
                let t = text.borrow().clone();
                if is_code_file(&p) {
                    let theme = theme_sig.get_untracked();
                    if let Ok(html) = highlight(&p, &t, &theme).await {
                        if destroyed.get() || seq != render_seq.get() {
                            return;
                        }
                        if !html.is_empty() {
                            el.set_inner_html(&format!(r#"<div class="code-view">{html}</div>"#));
                            return;
                        }
                    }
                }
                if destroyed.get() || seq != render_seq.get() {
                    return;
                }
                el.set_inner_html("");
                let doc = web_sys::window().and_then(|w| w.document()).expect("document");
                if let Ok(pre) = doc.create_element("pre") {
                    pre.set_class_name("text-view");
                    pre.set_text_content(Some(&t));
                    let _ = el.append_child(&pre);
                }
            });
        })
    };

    // Theme change: re-highlight.
    {
        let (render, finder_slot, last_theme, loaded) = (render.clone(), finder_slot.clone(), last_theme.clone(), loaded.clone());
        Effect::new(move |_| {
            let t = ctx.theme.get();
            if *last_theme.borrow() == t {
                return;
            }
            *last_theme.borrow_mut() = t;
            if !loaded.get() {
                return;
            }
            if let Some(f) = finder_slot.borrow().as_ref() {
                f.clear();
            }
            if let Some(el) = host.get_untracked() {
                render(el.unchecked_into());
            }
        });
    }

    {
        let (destroyed, path, text, loaded, finder_slot, render, ctx) = (
            destroyed.clone(),
            path.clone(),
            text.clone(),
            loaded.clone(),
            finder_slot.clone(),
            render.clone(),
            ctx.clone(),
        );
        host.on_load(move |el| {
            let el: Element = el.unchecked_into();
            spawn_local(async move {
                let p = path.borrow().clone();
                let t = match read_text(ctx.root, &p).await {
                    Ok(t) => t,
                    Err(e) => {
                        (ctx.set_status)(format!("Cannot open: {e}"));
                        return;
                    }
                };
                if destroyed.get() {
                    return;
                }
                *text.borrow_mut() = t.clone();
                loaded.set(true);
                StatsRefresher { ctx: ctx.clone(), seq: Rc::new(Cell::new(0)), destroyed: destroyed.clone() }.refresh(t);
                render(el.clone());

                let host_el = el.clone();
                let finder = DomFinder::new(move || Some(host_el.clone()));
                *finder_slot.borrow_mut() = Some(finder.clone());

                let (f1, ctx1) = (finder.clone(), ctx.clone());
                let find: Rc<dyn Fn(String, bool, bool) -> LocalFuture<FindCount>> = Rc::new(move |q, fwd, again| {
                    let c = f1.find(&q, fwd, again);
                    (ctx1.on_find_count)(c);
                    Box::pin(async move { c })
                });
                let (f2, ctx2) = (finder.clone(), ctx.clone());
                let clear: Rc<dyn Fn()> = Rc::new(move || {
                    let c = f2.clear();
                    (ctx2.on_find_count)(c);
                });
                let (path3, render3, el3, finder3) = (path.clone(), render.clone(), el.clone(), finder.clone());
                let set_path: Rc<dyn Fn(String)> = Rc::new(move |np| {
                    let was_code = is_code_file(&path3.borrow());
                    *path3.borrow_mut() = np.clone();
                    if was_code != is_code_file(&np) || is_code_file(&np) {
                        finder3.clear();
                        render3(el3.clone());
                    }
                });
                (ctx.register)(ViewerApi {
                    can_edit: true,
                    find: Some(find),
                    clear_find: Some(clear),
                    save: None,
                    jump_to_heading: None,
                    set_path: Some(set_path),
                    goto_line: None,
                });
            });
        });
    }

    {
        let cleanup = Local::new(destroyed);
        on_cleanup(move || cleanup.take().set(true));
    }

    view! { <div class="text-view-host" node_ref=host></div> }
}

#[component]
fn TextEditor(ctx: ViewerCtx) -> impl IntoView {
    let ta_ref = NodeRef::<html::Textarea>::new();
    let destroyed = Rc::new(Cell::new(false));
    let path = Rc::new(RefCell::new(ctx.path.clone()));
    let original = Rc::new(RefCell::new(String::new()));
    let stats_debounce = Rc::new(Debounce::default());
    let refresher = StatsRefresher { ctx: ctx.clone(), seq: Rc::new(Cell::new(0)), destroyed: destroyed.clone() };

    {
        let (destroyed, path, original, ctx, refresher) =
            (destroyed.clone(), path.clone(), original.clone(), ctx.clone(), refresher.clone());
        ta_ref.on_load(move |ta| {
            let ta: HtmlTextAreaElement = ta.unchecked_into();
            let _ = ta.set_attribute("readonly", "");
            spawn_local(async move {
                let p = path.borrow().clone();
                let t = match read_text(ctx.root, &p).await {
                    Ok(t) => t,
                    Err(e) => {
                        (ctx.set_status)(format!("Cannot open: {e}"));
                        return;
                    }
                };
                if destroyed.get() {
                    return;
                }
                ta.set_value(&t);
                let _ = ta.remove_attribute("readonly");
                *original.borrow_mut() = t.clone();
                refresher.refresh(t);
                let ta_focus = ta.clone();
                super::basic::text_util::set_timeout(0, move || {
                    let _ = ta_focus.focus();
                });

                let finder = TextareaFinder::new(ta.clone());
                let (f1, ctx1) = (finder.clone(), ctx.clone());
                let find: Rc<dyn Fn(String, bool, bool) -> LocalFuture<FindCount>> = Rc::new(move |q, fwd, again| {
                    let c = f1.find(&q, fwd, again);
                    (ctx1.on_find_count)(c);
                    Box::pin(async move { c })
                });
                let (f2, ctx2) = (finder, ctx.clone());
                let clear: Rc<dyn Fn()> = Rc::new(move || {
                    let c = f2.clear();
                    (ctx2.on_find_count)(c);
                });
                let (ta3, path3, original3, ctx3) = (ta.clone(), path.clone(), original.clone(), ctx.clone());
                let save: Rc<dyn Fn() -> LocalFuture<Result<bool, String>>> = Rc::new(move || {
                    let (ta, path, original, ctx) = (ta3.clone(), path3.clone(), original3.clone(), ctx3.clone());
                    Box::pin(async move {
                        let content = ta.value();
                        let p = path.borrow().clone();
                        write_text(ctx.root, &p, &content).await?;
                        *original.borrow_mut() = content;
                        (ctx.on_dirty)(ta.value() != *original.borrow());
                        Ok(true)
                    })
                });
                let path4 = path.clone();
                let set_path: Rc<dyn Fn(String)> = Rc::new(move |np| *path4.borrow_mut() = np);
                (ctx.register)(ViewerApi {
                    can_edit: true,
                    find: Some(find),
                    clear_find: Some(clear),
                    save: Some(save),
                    jump_to_heading: None,
                    set_path: Some(set_path),
                    goto_line: None,
                });
            });
        });
    }

    {
        let cleanup = Local::new((destroyed, stats_debounce.clone()));
        on_cleanup(move || {
            let (d, db) = cleanup.take();
            d.set(true);
            db.cancel();
        });
    }

    let (ctx_i, original_i, db_i) = (ctx.clone(), original.clone(), stats_debounce);
    view! {
        <textarea class="editor full" spellcheck="false" node_ref=ta_ref
            on:input=move |_| {
                let Some(ta) = ta_ref.get_untracked() else { return };
                let value = ta.value();
                (ctx_i.on_dirty)(value != *original_i.borrow());
                let r = refresher.clone();
                db_i.call(180, move || r.refresh(value));
            }
            on:keydown=move |e: web_sys::KeyboardEvent| {
                if e.key() == "Tab" {
                    e.prevent_default();
                    if let Some(ta) = ta_ref.get_untracked() {
                        insert_tab(&ta);
                    }
                }
            }></textarea>
    }
}
