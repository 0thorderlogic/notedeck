//! App state (port of `S` in `ui/app.js`) as Leptos signals, provided through context.
//!
//! Contract for every UI module: get it with `use_store()`; never keep a second copy of these
//! values. Keys of open folders are `key(root, path)` strings, stored under the same
//! localStorage keys as the JS UI ("expanded", "collapsedRoots") so both UIs share them.

use std::collections::{HashMap, HashSet};

use leptos::prelude::*;
use notedeck_types::{Config, Node};

use crate::util::{storage_get, storage_set};
use crate::viewers::ViewerApi;

/// What the main area shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Current {
    Entry { root: u32, path: String, kind: String, is_dir: bool },
    Tag(String),
}

impl Current {
    pub fn key(&self) -> Option<String> {
        match self {
            Current::Entry { root, path, .. } => Some(key(*root, path)),
            Current::Tag(_) => None,
        }
    }
}

pub fn key(root: u32, path: &str) -> String {
    format!("{root}:{path}")
}

#[derive(Clone, Copy)]
pub struct Store {
    pub config: RwSignal<Config>,
    /// root id -> tree from `list_tree`
    pub trees: RwSignal<HashMap<u32, Vec<Node>>>,
    pub expanded: RwSignal<HashSet<String>>,
    pub collapsed_roots: RwSignal<HashSet<u32>>,
    pub current: RwSignal<Option<Current>>,
    /// Status bar text.
    pub status: RwSignal<String>,
    pub dirty: RwSignal<bool>,
    pub edit: RwSignal<bool>,
    /// The open viewer's controller (find, save, outline …), set by the viewer when it mounts.
    pub viewer: StoredValue<Option<ViewerApi>, LocalStorage>,
}

impl Store {
    pub fn new() -> Self {
        let expanded: HashSet<String> = storage_get("expanded")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let collapsed: HashSet<u32> = storage_get("collapsedRoots")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Store {
            config: RwSignal::new(Config::default()),
            trees: RwSignal::new(HashMap::new()),
            expanded: RwSignal::new(expanded),
            collapsed_roots: RwSignal::new(collapsed),
            current: RwSignal::new(None),
            status: RwSignal::new(String::new()),
            dirty: RwSignal::new(false),
            edit: RwSignal::new(false),
            viewer: StoredValue::new_local(None),
        }
    }

    pub fn save_expanded(&self) {
        let ex: Vec<String> = self.expanded.get_untracked().into_iter().collect();
        let cr: Vec<u32> = self.collapsed_roots.get_untracked().into_iter().collect();
        storage_set("expanded", &serde_json::to_string(&ex).unwrap_or_default());
        storage_set("collapsedRoots", &serde_json::to_string(&cr).unwrap_or_default());
    }

    /// Find a node in the loaded trees.
    pub fn find_node(&self, root: u32, path: &str) -> Option<Node> {
        fn walk(nodes: &[Node], path: &str) -> Option<Node> {
            for n in nodes {
                if n.path == path {
                    return Some(n.clone());
                }
                if path.starts_with(&format!("{}/", n.path)) {
                    if let Some(c) = n.children.as_deref().and_then(|c| walk(c, path)) {
                        return Some(c);
                    }
                }
            }
            None
        }
        self.trees.with_untracked(|t| t.get(&root).and_then(|nodes| walk(nodes, path)))
    }
}

pub fn use_store() -> Store {
    expect_context::<Store>()
}
