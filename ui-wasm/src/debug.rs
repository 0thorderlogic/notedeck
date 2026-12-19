//! Debug-only `window.__ndw`, the Leptos counterpart of the JS UI's `window.__nd`, so the
//! `NOTEDECK_EVAL_FILE` probes can drive the app. Keep these entry points working (agents'
//! probes rely on them); add more as needed:
//! - `openEntry(root, path)`  open a file or folder
//! - `setEdit(bool)`          switch view/edit mode for the open file
//! - `find(q, forward, again)` -> Promise<{current,total}> through the viewer's API
//! - `clearFind()`, `save()` -> Promise<"ok"|error>
//! - `state()`                -> JSON string of a few store values

use leptos::prelude::*;
use wasm_bindgen::prelude::*;

use crate::state::{Current, Store};

pub fn install(store: Store) {
    let Some(win) = web_sys::window() else { return };
    let obj = js_sys::Object::new();

    let open = Closure::<dyn Fn(u32, String)>::new(move |root: u32, path: String| {
        let node = store.find_node(root, &path);
        let (kind, is_dir) = node.map(|n| (n.kind, n.is_dir)).unwrap_or(("other".into(), false));
        store.current.set(Some(Current::Entry { root, path, kind, is_dir }));
    });
    let _ = js_sys::Reflect::set(&obj, &"openEntry".into(), open.as_ref());
    open.forget();

    let state = Closure::<dyn Fn() -> JsValue>::new(move || {
        let s = serde_json::json!({
            "roots": store.config.with_untracked(|c| c.roots.len()),
            "trees": store.trees.with_untracked(|t| t.len()),
            "current": format!("{:?}", store.current.get_untracked()),
            "status": store.status.get_untracked(),
        });
        JsValue::from_str(&s.to_string())
    });
    let _ = js_sys::Reflect::set(&obj, &"state".into(), state.as_ref());
    state.forget();

    let set_edit = Closure::<dyn Fn(bool)>::new(move |on: bool| store.edit.set(on));
    let _ = js_sys::Reflect::set(&obj, &"setEdit".into(), set_edit.as_ref());
    set_edit.forget();

    let find = Closure::<dyn Fn(String, bool, bool) -> js_sys::Promise>::new(move |q: String, fwd: bool, again: bool| {
        let api = store.viewer.get_value();
        wasm_bindgen_futures::future_to_promise(async move {
            let Some(f) = api.and_then(|a| a.find) else { return Ok(JsValue::NULL) };
            let c = f(q, fwd, again).await;
            Ok(JsValue::from_str(&format!("{{\"current\":{},\"total\":{}}}", c.current, c.total)))
        })
    });
    let _ = js_sys::Reflect::set(&obj, &"find".into(), find.as_ref());
    find.forget();

    let clear = Closure::<dyn Fn()>::new(move || {
        if let Some(f) = store.viewer.get_value().and_then(|a| a.clear_find) {
            f();
        }
    });
    let _ = js_sys::Reflect::set(&obj, &"clearFind".into(), clear.as_ref());
    clear.forget();

    let save = Closure::<dyn Fn() -> js_sys::Promise>::new(move || {
        let api = store.viewer.get_value();
        wasm_bindgen_futures::future_to_promise(async move {
            let Some(f) = api.and_then(|a| a.save) else { return Ok(JsValue::from_str("no-save")) };
            match f().await {
                Ok(_) => Ok(JsValue::from_str("ok")),
                Err(e) => Ok(JsValue::from_str(&e)),
            }
        })
    });
    let _ = js_sys::Reflect::set(&obj, &"save".into(), save.as_ref());
    save.forget();

    let _ = js_sys::Reflect::set(&win, &"__ndw".into(), &obj);
}
