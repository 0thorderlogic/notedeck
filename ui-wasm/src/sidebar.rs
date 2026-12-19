//! Sidebar library trees (stage 1: browse and open; stage 3 adds favorites, recent, tags,
//! drag/drop, context menus and keyboard navigation). Markup matches the JS UI so `app.css`
//! applies unchanged.

use leptos::prelude::*;
use notedeck_types::Node;

use crate::state::{key, use_store, Current};
use crate::util::{icon, kind_icon};

fn count_files(nodes: &[Node]) -> usize {
    nodes.iter().map(|n| if n.is_dir { n.children.as_deref().map_or(0, count_files) } else { 1 }).sum()
}

/// Open or toggle an entry, as a click on its row does.
pub fn activate(root: u32, node: &Node) {
    let store = use_store();
    if node.is_dir {
        let k = key(root, &node.path);
        store.expanded.update(|e| {
            if !e.remove(&k) {
                e.insert(k);
            }
        });
        store.save_expanded();
    }
    store.current.set(Some(Current::Entry { root, path: node.path.clone(), kind: node.kind.clone(), is_dir: node.is_dir }));
}

#[component]
fn TreeRows(root: u32, nodes: Vec<Node>, depth: u32) -> impl IntoView {
    let store = use_store();
    nodes
        .into_iter()
        .map(|n| {
            let k = key(root, &n.path);
            let (k1, k2, k3) = (k.clone(), k.clone(), k);
            let is_open = move || store.expanded.with(|e| e.contains(&k1));
            let active = move || store.current.with(|c| c.as_ref().and_then(Current::key).as_deref() == Some(k2.as_str()));
            let node = n.clone();
            let kind = n.kind.clone();
            let kind_attr = n.kind.clone();
            let children = n.children.clone().unwrap_or_default();
            let is_dir = n.is_dir;
            view! {
                <li>
                    <div
                        class="row"
                        class:active=active
                        data-root=root
                        data-path=n.path.clone()
                        data-dir=if is_dir { "1" } else { "0" }
                        data-kind=kind_attr
                        style=format!("--depth:{depth}")
                        title=n.name.clone()
                        on:click=move |_| activate(root, &node)
                    >
                        <span
                            class="twisty"
                            class:open=is_open.clone()
                            class:none=!is_dir
                            inner_html=if is_dir { icon("chevron", "") } else { String::new() }
                        ></span>
                        <span style="display:contents" inner_html=move || kind_icon(&kind, is_dir && is_open())></span>
                        <span class="label">{n.name.clone()}</span>
                    </div>
                    {move || {
                        let open = store.expanded.with(|e| e.contains(&k3));
                        (open && !children.is_empty()).then(|| {
                            view! { <ul><TreeRows root=root nodes=children.clone() depth=depth + 1/></ul> }.into_any()
                        })
                    }}
                </li>
            }
        })
        .collect_view()
}

#[component]
pub fn Trees() -> impl IntoView {
    let store = use_store();
    move || {
        let roots = store.config.with(|c| c.roots.clone());
        if roots.is_empty() {
            return view! { <div class="side-empty">"No library yet."</div> }.into_any();
        }
        roots
            .into_iter()
            .map(|r| {
                let id = r.id;
                let nodes = move || store.trees.with(|t| t.get(&id).cloned().unwrap_or_default());
                let open = move || !store.collapsed_roots.with(|c| c.contains(&id));
                let toggle = move |_| {
                    store.collapsed_roots.update(|c| {
                        if !c.remove(&id) {
                            c.insert(id);
                        }
                    });
                    store.save_expanded();
                };
                view! {
                    <div class="tree-root">
                        <div class="row root-row" data-root=id data-path="" data-dir="1" data-kind="folder" title=r.path.clone() on:click=toggle>
                            <span class="twisty" class:open=open inner_html=icon("chevron", "")></span>
                            <span style="display:contents" inner_html=icon("library", "")></span>
                            <span class="label">{r.name.clone()}</span>
                            <span class="count">{move || count_files(&nodes())}</span>
                        </div>
                        {move || open().then(|| view! { <ul><TreeRows root=id nodes=nodes() depth=1/></ul> })}
                    </div>
                }
            })
            .collect_view()
            .into_any()
    }
}
