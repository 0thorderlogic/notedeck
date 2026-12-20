//! Folder-as-a-Database views: Table, Kanban, and Gallery.
//!
//! Kanban uses column dropdowns (strictly NO HTML5 drag-and-drop).

use std::collections::BTreeMap;

use leptos::prelude::*;
use notedeck_types::{FolderViewResult, FolderViewRow};

use crate::state::use_store;
use crate::tauri::{query_folder_view, set_tags, update_note_property, FolderViewQuery};
use crate::util::{fmt_date, icon_view, kind_icon_static, spawn, storage_get, storage_set, toast_err};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderMode {
    Files,
    Table,
    Kanban,
    Gallery,
}

impl FolderMode {
    pub fn from_storage() -> Self {
        match storage_get("ndFolderMode").as_deref() {
            Some("table") => Self::Table,
            Some("kanban") => Self::Kanban,
            Some("gallery") => Self::Gallery,
            _ => Self::Files,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Table => "table",
            Self::Kanban => "kanban",
            Self::Gallery => "gallery",
        }
    }
}

/// Shared view-mode switcher bar rendered in both standard `FileList` and `FolderDbView`.
#[component]
pub fn FolderModeBar(mode: RwSignal<FolderMode>) -> impl IntoView {
    let btn = move |m: FolderMode, label: &'static str| {
        view! {
            <button
                class="fdb-mode-btn"
                class:active=move || mode.get() == m
                on:click=move |_| {
                    mode.set(m);
                    storage_set("ndFolderMode", m.as_str());
                }
            >{label}</button>
        }
    };
    view! {
        <div class="fdb-mode-bar" role="tablist" aria-label="Folder view mode">
            {btn(FolderMode::Files, "Files")}
            {btn(FolderMode::Table, "Table")}
            {btn(FolderMode::Kanban, "Kanban")}
            {btn(FolderMode::Gallery, "Gallery")}
        </div>
    }
}

fn meta_badges(row: &FolderViewRow) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = row.page_count {
        out.push(format!("{p} pg{}", if p == 1 { "" } else { "s" }));
    }
    if let Some(sheets) = &row.sheet_names {
        if !sheets.is_empty() {
            out.push(format!("{} sheet{}", sheets.len(), if sheets.len() == 1 { "" } else { "s" }));
        }
    }
    if let Some(s) = row.slide_count {
        out.push(format!("{s} slide{}", if s == 1 { "" } else { "s" }));
    }
    out
}

fn parse_tags_input(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().trim_start_matches('#').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn matches_query(row: &FolderViewRow, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    row.name.to_ascii_lowercase().contains(q)
        || row.title.to_ascii_lowercase().contains(q)
        || row.path.to_ascii_lowercase().contains(q)
        || row.tags.iter().any(|t| t.to_ascii_lowercase().contains(q))
}

#[component]
pub fn FolderDbView(
    root: u32,
    folder_path: String,
    folder_name: String,
    mode: RwSignal<FolderMode>,
) -> impl IntoView {
    let store = use_store();
    let subfolders = RwSignal::new(false);
    let filter_ext = RwSignal::new(String::new());
    let filter_tag = RwSignal::new(String::new());
    let search_q = RwSignal::new(String::new());
    let sort_by = RwSignal::new("name".to_string());
    let sort_asc = RwSignal::new(true);
    let group_by = RwSignal::new(String::new());
    let reload_tick = RwSignal::new(0u64);
    let data: RwSignal<Option<FolderViewResult>> = RwSignal::new(None);
    let error_msg: RwSignal<Option<String>> = RwSignal::new(None);

    let fp_eff = folder_path.clone();
    Effect::new(move |_| {
        let _tick = reload_tick.get();
        let inc = subfolders.get();
        let ext = filter_ext.get();
        let tag = filter_tag.get();
        let sb = sort_by.get();
        let dir = if sort_asc.get() { "asc" } else { "desc" };
        let fp = fp_eff.clone();
        spawn(async move {
            let q = FolderViewQuery {
                root,
                folder_path: &fp,
                include_subfolders: Some(inc),
                filter_ext: (!ext.is_empty()).then_some(ext.as_str()),
                filter_tag: (!tag.is_empty()).then_some(tag.as_str()),
                sort_by: Some(sb.as_str()),
                sort_dir: Some(dir),
            };
            match query_folder_view(&q).await {
                Ok(res) => {
                    if group_by.get_untracked().is_empty() {
                        if res.prop_keys.iter().any(|k| k == "status") {
                            group_by.set("status".into());
                        } else {
                            group_by.set("tag".into());
                        }
                    }
                    error_msg.set(None);
                    data.set(Some(res));
                }
                Err(e) => error_msg.set(Some(e)),
            }
        });
    });

    let toggle_sort = move |col: String| {
        if sort_by.get_untracked() == col {
            sort_asc.update(|a| *a = !*a);
        } else {
            sort_by.set(col);
            sort_asc.set(true);
        }
    };

    let open_file = move |path: String| {
        store.reveal_in_tree(root, &path);
        spawn(async move { store.open_entry(root, &path, None).await });
    };

    let save_prop = move |path: String, key: String, val: String| {
        spawn(async move {
            if let Err(e) = update_note_property(root, &path, &key, &val).await {
                toast_err(e);
            } else {
                reload_tick.update(|t| *t += 1);
            }
        });
    };

    let save_tags = move |path: String, raw: String| {
        let tags = parse_tags_input(&raw);
        spawn(async move {
            if let Err(e) = set_tags(root, &path, &tags).await {
                toast_err(e);
            } else {
                reload_tick.update(|t| *t += 1);
            }
        });
    };

    view! {
        <div class="folder-view fdb-view">
            <div class="folder-header fdb-header">
                <div class="fdb-title-row">
                    <h1>{folder_name}</h1>
                    <FolderModeBar mode=mode/>
                </div>
                <div class="fdb-controls">
                    <label class="fdb-check">
                        <input type="checkbox"
                            prop:checked=move || subfolders.get()
                            on:change=move |ev| subfolders.set(event_target_checked(&ev))/>
                        <span>"Subfolders"</span>
                    </label>
                    <div class="fdb-type-pills" role="group" aria-label="File type filter">
                        {[("", "All"), ("md", "MD"), ("pdf", "PDF"), ("tex", "TeX"), ("xlsx", "Sheets"), ("docx", "Office"), ("html", "HTML")]
                            .into_iter()
                            .map(|(ext, label)| {
                                view! {
                                    <button
                                        class="fdb-type-pill"
                                        class:active=move || filter_ext.get() == ext
                                        on:click=move |_| filter_ext.set(ext.to_string())
                                    >{label}</button>
                                }
                            })
                            .collect_view()}
                    </div>
                    <select class="fdb-select" aria-label="Filter by tag"
                        prop:value=move || filter_tag.get()
                        on:change=move |ev| filter_tag.set(event_target_value(&ev))>
                        <option value="">"All tags"</option>
                        {move || data.with(|d| d.as_ref().map(|r| r.all_tags.clone()).unwrap_or_default())
                            .into_iter()
                            .map(|tag| view! { <option value=tag.clone()>{format!("#{tag}")}</option> })
                            .collect_view()}
                    </select>
                    {move || (mode.get() == FolderMode::Kanban).then(|| {
                        let mut prop_keys = data.with(|d| d.as_ref().map(|r| r.prop_keys.clone()).unwrap_or_default());
                        for required in ["status", "priority"] {
                            if !prop_keys.iter().any(|k| k == required) {
                                prop_keys.insert(0, required.to_string());
                            }
                        }
                        view! {
                            <select class="fdb-select" aria-label="Group by"
                                prop:value=move || group_by.get()
                                on:change=move |ev| group_by.set(event_target_value(&ev))>
                                <option value="tag">"Group: Tag"</option>
                                {prop_keys.into_iter().map(|k| {
                                    let lbl = format!("Group: {k}");
                                    view! { <option value=k>{lbl}</option> }
                                }).collect_view()}
                            </select>
                        }
                    })}
                    <div class="folder-filter">
                        {icon_view("search", "")}
                        <input placeholder="Filter" spellcheck="false" autocomplete="off"
                            prop:value=move || search_q.get()
                            on:input=move |ev| search_q.set(event_target_value(&ev))/>
                    </div>
                </div>
            </div>

            {move || {
                if let Some(err) = error_msg.get() {
                    return view! { <div class="fdb-empty">{format!("Could not load folder view: {err}")}</div> }.into_any();
                }
                let Some(res) = data.get() else {
                    return view! { <div class="fdb-empty">"Loading\u{2026}"</div> }.into_any();
                };
                let q = search_q.get().trim().to_ascii_lowercase();
                let rows: Vec<FolderViewRow> = res.rows.into_iter().filter(|r| matches_query(r, &q)).collect();
                let prop_keys = res.prop_keys;

                match mode.get() {
                    FolderMode::Table => {
                        let sort_hdr = |key: String, label: String| {
                            let k_act = key.clone();
                            let k_arr = key.clone();
                            let k_clk = key;
                            view! {
                                <th class="fdb-th">
                                    <button class="sort-col" class:active=move || sort_by.get() == k_act
                                        on:click=move |_| toggle_sort(k_clk.clone())>
                                        <span>{label}</span>
                                        {move || (sort_by.get() == k_arr).then(|| icon_view(if sort_asc.get() { "sortAsc" } else { "sortDesc" }, "sort-arrow"))}
                                    </button>
                                </th>
                            }
                        };
                        view! {
                            <div class="fdb-table-wrap">
                                <table class="fdb-table">
                                    <thead>
                                        <tr>
                                            {sort_hdr("name".into(), "Name".into())}
                                            {sort_hdr("ext".into(), "Type".into())}
                                            <th class="fdb-th">"Tags"</th>
                                            {prop_keys.iter().map(|pk| sort_hdr(pk.clone(), pk.clone())).collect_view()}
                                            {sort_hdr("modified".into(), "Modified".into())}
                                        </tr>
                                    </thead>
                                    <tbody>
                                        {rows.into_iter().map(|row| {
                                            let p_open = row.path.clone();
                                            let p_tags = row.path.clone();
                                            let p_tags_k = row.path.clone();
                                            let orig_tags_b = row.tags.clone();
                                            let orig_tags_k = row.tags.clone();
                                            let tags_val = row.tags.join(", ");
                                            let title = if row.title.is_empty() { row.name.clone() } else { row.title.clone() };
                                            let prop_cells = prop_keys.iter().map(|pk| {
                                                let cur = row.props.get(pk).cloned().unwrap_or_default();
                                                let cur_b = cur.clone();
                                                let cur_k = cur.clone();
                                                let p_b = row.path.clone();
                                                let p_k = row.path.clone();
                                                let k_b = pk.clone();
                                                let k_k = pk.clone();
                                                view! {
                                                    <td class="fdb-td">
                                                        <input class="fdb-cell-input" value=cur
                                                            on:blur=move |ev| {
                                                                let next = event_target_value(&ev);
                                                                if next != cur_b {
                                                                    save_prop(p_b.clone(), k_b.clone(), next);
                                                                }
                                                            }
                                                            on:keydown=move |ev: web_sys::KeyboardEvent| {
                                                                if ev.key() == "Enter" {
                                                                    ev.prevent_default();
                                                                    let next = event_target_value(&ev);
                                                                    if next != cur_k {
                                                                        save_prop(p_k.clone(), k_k.clone(), next);
                                                                    }
                                                                }
                                                            }/>
                                                    </td>
                                                }
                                            }).collect_view();
                                            view! {
                                                <tr class="fdb-tr">
                                                    <td class="fdb-td fdb-name-cell">
                                                        <button class="fdb-open-btn" title=row.path.clone() on:click=move |_| open_file(p_open.clone())>
                                                            {kind_icon_static(&row.kind)}
                                                            <span>{title}</span>
                                                        </button>
                                                    </td>
                                                    <td class="fdb-td muted">{if row.ext.is_empty() { row.kind.clone() } else { format!(".{}", row.ext) }}</td>
                                                    <td class="fdb-td">
                                                        {(!row.tags.is_empty()).then(|| view! {
                                                            <div class="fdb-tag-chips">
                                                                {row.tags.iter().map(|t| view! { <span class="fdb-tag-chip">{format!("#{t}")}</span> }).collect_view()}
                                                            </div>
                                                        })}
                                                        <input class="fdb-cell-input" value=tags_val placeholder="tag1, tag2"
                                                            on:blur=move |ev| {
                                                                let next = event_target_value(&ev);
                                                                if parse_tags_input(&next) != orig_tags_b {
                                                                    save_tags(p_tags.clone(), next);
                                                                }
                                                            }
                                                            on:keydown=move |ev: web_sys::KeyboardEvent| {
                                                                if ev.key() == "Enter" {
                                                                    ev.prevent_default();
                                                                    let next = event_target_value(&ev);
                                                                    if parse_tags_input(&next) != orig_tags_k {
                                                                        save_tags(p_tags_k.clone(), next);
                                                                    }
                                                                }
                                                            }/>
                                                    </td>
                                                    {prop_cells}
                                                    <td class="fdb-td muted">{fmt_date(row.modified)}</td>
                                                </tr>
                                            }
                                        }).collect_view()}
                                    </tbody>
                                </table>
                            </div>
                        }.into_any()
                    }
                    FolderMode::Kanban => {
                        let gb = group_by.get();
                        let is_tag = gb == "tag" || gb.is_empty();
                        let mut cols: BTreeMap<String, Vec<FolderViewRow>> = BTreeMap::new();
                        for r in rows {
                            let col_key = if is_tag {
                                r.tags.first().cloned().unwrap_or_else(|| "Untagged".into())
                            } else {
                                r.props.get(&gb).filter(|v| !v.trim().is_empty()).cloned().unwrap_or_else(|| "Uncategorized".into())
                            };
                            cols.entry(col_key).or_default().push(r);
                        }
                        let col_names: Vec<String> = cols.keys().cloned().collect();
                        if cols.is_empty() {
                            return view! { <div class="fdb-empty">"No files match the current filter."</div> }.into_any();
                        }
                        view! {
                            <div class="fdb-kanban">
                                {cols.into_iter().map(|(col_name, items)| {
                                    let count = items.len();
                                    let target_cols = col_names.clone();
                                    let gb_card = gb.clone();
                                    view! {
                                        <section class="fdb-col">
                                            <header class="fdb-col-head">
                                                <strong>{col_name.clone()}</strong>
                                                <span class="fdb-col-count">{count}</span>
                                            </header>
                                            <div class="fdb-col-cards">
                                                {items.into_iter().map(|row| {
                                                    let p_open = row.path.clone();
                                                    let p_move = row.path.clone();
                                                    let title = if row.title.is_empty() { row.name.clone() } else { row.title.clone() };
                                                    let badges = meta_badges(&row);
                                                    let move_opts = target_cols.clone();
                                                    let cur_col = col_name.clone();
                                                    let cur_col_m = col_name.clone();
                                                    let existing_tags = row.tags.clone();
                                                    let gb_m = gb_card.clone();
                                                    view! {
                                                        <article class="fdb-card">
                                                            <button class="fdb-card-open" on:click=move |_| open_file(p_open.clone())>
                                                                <div class="fdb-card-title">{kind_icon_static(&row.kind)}<span>{title}</span></div>
                                                                <div class="fdb-card-meta">
                                                                    {(!row.ext.is_empty()).then(|| view! { <span class="fdb-badge">{format!(".{}", row.ext)}</span> })}
                                                                    {badges.into_iter().map(|b| view! { <span class="fdb-badge">{b}</span> }).collect_view()}
                                                                </div>
                                                            </button>
                                                            <div class="fdb-card-move">
                                                                <select class="fdb-move-select" aria-label="Move to column"
                                                                    prop:value=cur_col.clone()
                                                                    on:change=move |ev| {
                                                                        let next = event_target_value(&ev);
                                                                        if next == cur_col_m {
                                                                            return;
                                                                        }
                                                                        if is_tag {
                                                                            let mut updated: Vec<String> = existing_tags
                                                                                .iter()
                                                                                .filter(|t| *t != &cur_col_m)
                                                                                .cloned()
                                                                                .collect();
                                                                            if next != "Untagged" && !updated.iter().any(|t| t == &next) {
                                                                                updated.push(next);
                                                                            }
                                                                            save_tags(p_move.clone(), updated.join(", "));
                                                                        } else {
                                                                            let val = if next == "Uncategorized" { String::new() } else { next };
                                                                            save_prop(p_move.clone(), gb_m.clone(), val);
                                                                        }
                                                                    }>
                                                                    {move_opts.into_iter().map(|c| {
                                                                        let selected = c == cur_col;
                                                                        let val = c.clone();
                                                                        view! { <option value=val selected=selected>{c}</option> }
                                                                    }).collect_view()}
                                                                </select>
                                                            </div>
                                                        </article>
                                                    }
                                                }).collect_view()}
                                            </div>
                                        </section>
                                    }
                                }).collect_view()}
                            </div>
                        }.into_any()
                    }
                    FolderMode::Gallery | FolderMode::Files => {
                        if rows.is_empty() {
                            return view! { <div class="fdb-empty">"No files match the current filter."</div> }.into_any();
                        }
                        view! {
                            <div class="fdb-gallery">
                                {rows.into_iter().map(|row| {
                                    let p_open = row.path.clone();
                                    let title = if row.title.is_empty() { row.name.clone() } else { row.title.clone() };
                                    let badges = meta_badges(&row);
                                    let tags = row.tags.clone();
                                    let props: Vec<(String, String)> = row.props.into_iter().take(4).collect();
                                    view! {
                                        <button class="fdb-gcard" title=row.path.clone() on:click=move |_| open_file(p_open.clone())>
                                            <div class="fdb-gcard-head">
                                                {kind_icon_static(&row.kind)}
                                                <span class="fdb-gcard-ext">{if row.ext.is_empty() { row.kind.clone() } else { format!(".{}", row.ext) }}</span>
                                                <span class="fdb-gcard-date">{fmt_date(row.modified)}</span>
                                            </div>
                                            <div class="fdb-gcard-title">{title}</div>
                                            {(!badges.is_empty()).then(|| view! {
                                                <div class="fdb-card-meta">
                                                    {badges.into_iter().map(|b| view! { <span class="fdb-badge">{b}</span> }).collect_view()}
                                                </div>
                                            })}
                                            {(!tags.is_empty()).then(|| view! {
                                                <div class="fdb-card-meta">
                                                    {tags.into_iter().take(4).map(|t| view! { <span class="fdb-tag">{format!("#{t}")}</span> }).collect_view()}
                                                </div>
                                            })}
                                            {(!props.is_empty()).then(|| view! {
                                                <div class="fdb-gcard-props">
                                                    {props.into_iter().map(|(k, v)| view! {
                                                        <div class="fdb-prop-line"><span class="muted">{format!("{k}: ")}</span><span>{v}</span></div>
                                                    }).collect_view()}
                                                </div>
                                            })}
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        }.into_any()
                    }
                }
            }}
        </div>
    }
}
