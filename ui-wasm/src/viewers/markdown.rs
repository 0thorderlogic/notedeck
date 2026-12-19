//! Markdown viewer (viewers.js `markdownView`) and editor entry point. OWNER: text-viewers agent.

use std::cell::RefCell;
use std::rc::Rc;

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use notedeck_types::HeadingItem;
use web_sys::HtmlIFrameElement;

use super::basic::text_util::{
    build_md_doc, listen_frame, markdown_css, on_load_once, post, read_text, render_md, FindWaiter, Local,
};
use super::common::{dir_url, frame, next_token};
use super::split::SplitEditor;
use super::{FindCount, LocalFuture, ViewerApi, ViewerCtx};

/// Message `type: "theme"` with the app theme and the custom-theme preview colours.
pub fn theme_msg(theme: &str, vars: Option<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({ "type": "theme", "theme": theme, "vars": vars })
}

#[component]
pub fn MarkdownView(ctx: ViewerCtx) -> impl IntoView {
    let host = NodeRef::<html::Div>::new();
    let token = next_token();
    let destroyed = Rc::new(std::cell::Cell::new(false));
    let pf: Rc<RefCell<Option<HtmlIFrameElement>>> = Rc::new(RefCell::new(None));
    let path = Rc::new(RefCell::new(ctx.path.clone()));
    let outline: Rc<RefCell<Vec<HeadingItem>>> = Rc::new(RefCell::new(Vec::new()));
    let waiter = Rc::new(FindWaiter::default());
    let guard: Rc<RefCell<Option<super::basic::text_util::MsgGuard>>> = Rc::new(RefCell::new(None));

    // Theme / custom-theme colours: push into the frame whenever they change.
    {
        let pf = pf.clone();
        let token = token.clone();
        Effect::new(move |_| {
            let theme = ctx.theme.get();
            let vars = ctx.preview_vars.get();
            if let Some(f) = pf.borrow().as_ref() {
                post(f, &token, theme_msg(&theme, vars));
            }
        });
    }

    {
        let (destroyed, pf, path, outline, waiter, guard, token, ctx) = (
            destroyed.clone(),
            pf.clone(),
            path.clone(),
            outline.clone(),
            waiter.clone(),
            guard.clone(),
            token.clone(),
            ctx.clone(),
        );
        host.on_load(move |el| {
            spawn_local(async move {
                let loaded = async {
                    let text = read_text(ctx.root, &path.borrow().clone()).await?;
                    let css = markdown_css().await?;
                    let r = render_md(&text).await?;
                    Ok::<_, String>((css, r))
                }
                .await;
                if destroyed.get() {
                    return;
                }
                let (css, r) = match loaded {
                    Ok(v) => v,
                    Err(e) => {
                        (ctx.set_status)(format!("Cannot open: {e}"));
                        return;
                    }
                };
                (ctx.on_stats)(r.stats);
                (ctx.on_outline)(r.outline.clone());
                *outline.borrow_mut() = r.outline;

                let theme = ctx.theme.get_untracked();
                let base = dir_url(ctx.root, &path.borrow());
                let doc = build_md_doc(&r.html, &css, &theme, &base, &token);
                let f = frame(None, Some(&doc));
                {
                    let (f2, token, ctx2) = (f.clone(), token.clone(), ctx.clone());
                    on_load_once(&f, move || {
                        let t = ctx2.theme.get_untracked();
                        let v = ctx2.preview_vars.get_untracked();
                        post(&f2, &token, theme_msg(&t, v));
                    });
                }
                let _ = el.append_child(&f);
                *pf.borrow_mut() = Some(f);

                // Messages from the frame: only from this frame's window, with our token.
                let g = {
                    let pf = pf.clone();
                    let (on_count, waiter) = (ctx.on_find_count.clone(), waiter.clone());
                    listen_frame(
                        move || pf.borrow().clone(),
                        token.clone(),
                        move |m| {
                            if m.kind == "find-count" {
                                let c = FindCount { current: m.current, total: m.total };
                                on_count(c);
                                waiter.deliver(c);
                            }
                        },
                    )
                };
                *guard.borrow_mut() = Some(g);

                let api = {
                    let (pf1, tk1, w1) = (pf.clone(), token.clone(), waiter.clone());
                    let find: Rc<dyn Fn(String, bool, bool) -> LocalFuture<FindCount>> =
                        Rc::new(move |query, forward, again| {
                            let fut = w1.arm();
                            if let Some(f) = pf1.borrow().as_ref() {
                                post(f, &tk1, serde_json::json!({"type":"find","query":query,"forward":forward,"again":again}));
                            }
                            Box::pin(fut)
                        });
                    let (pf2, tk2) = (pf.clone(), token.clone());
                    let clear: Rc<dyn Fn()> = Rc::new(move || {
                        if let Some(f) = pf2.borrow().as_ref() {
                            post(f, &tk2, serde_json::json!({"type":"clear-find"}));
                        }
                    });
                    let (pf3, tk3, ol) = (pf.clone(), token.clone(), outline.clone());
                    let jump: Rc<dyn Fn(usize)> = Rc::new(move |idx| {
                        let index = ol.borrow().get(idx).map(|h| h.index);
                        // viewers.js posts the number itself as the target for a numeric jump.
                        if let Some(f) = pf3.borrow().as_ref() {
                            post(f, &tk3, serde_json::json!({"type":"scroll-heading","target":idx,"index":index}));
                        }
                    });
                    let (pf4, tk4, path4, root4) = (pf.clone(), token.clone(), path.clone(), ctx.root);
                    let set_path: Rc<dyn Fn(String)> = Rc::new(move |p| {
                        *path4.borrow_mut() = p.clone();
                        if let Some(f) = pf4.borrow().as_ref() {
                            post(f, &tk4, serde_json::json!({"type":"base","href":dir_url(root4, &p)}));
                        }
                    });
                    ViewerApi {
                        can_edit: true,
                        find: Some(find),
                        clear_find: Some(clear),
                        save: None,
                        jump_to_heading: Some(jump),
                        set_path: Some(set_path),
                        goto_line: None,
                    }
                };
                (ctx.register)(api);
            });
        });
    }

    {
        let (destroyed, guard, pf) = (destroyed.clone(), guard.clone(), pf.clone());
        let cleanup = Local::new((destroyed, guard, pf));
        on_cleanup(move || {
            let (destroyed, guard, pf) = cleanup.take();
            destroyed.set(true);
            let g = guard.borrow_mut().take();
            if let Some(g) = g {
                g.remove();
            }
            let f = pf.borrow_mut().take();
            if let Some(f) = f {
                f.remove();
            }
        });
    }

    view! { <div class="nd-host" style="display: contents" node_ref=host></div> }
}

#[component]
pub fn MarkdownEditor(ctx: ViewerCtx) -> impl IntoView {
    view! { <SplitEditor ctx=ctx is_md=true/> }
}
