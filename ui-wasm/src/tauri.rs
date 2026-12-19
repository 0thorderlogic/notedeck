//! Tauri IPC from WASM: `invoke` and `listen` through `window.__TAURI__` (`withGlobalTauri`).
//!
//! Arguments are serialized with serde-wasm-bindgen in JSON-compatible mode (maps become plain
//! objects), so commands receive exactly what the JS UI sends. Tauri expects camelCase argument
//! names for snake_case Rust parameters (`sheetIndex` for `sheet_index`), as in the JS UI.

use serde::de::DeserializeOwned;
use serde::Serialize;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["__TAURI__", "core"], js_name = invoke, catch)]
    async fn invoke_raw(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["__TAURI__", "event"], js_name = listen, catch)]
    async fn listen_raw(event: &str, handler: &Closure<dyn FnMut(JsValue)>) -> Result<JsValue, JsValue>;
}

fn to_js<A: Serialize>(args: &A) -> Result<JsValue, String> {
    args.serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| format!("cannot encode arguments: {e}"))
}

fn err_text(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

/// Call a Tauri command and decode its JSON result.
pub async fn invoke<A: Serialize, T: DeserializeOwned>(cmd: &str, args: &A) -> Result<T, String> {
    let v = invoke_raw(cmd, to_js(args)?).await.map_err(err_text)?;
    serde_wasm_bindgen::from_value(v).map_err(|e| format!("{cmd}: cannot decode result: {e}"))
}

/// Call a Tauri command whose result is ignored (or `()`).
pub async fn invoke_unit<A: Serialize>(cmd: &str, args: &A) -> Result<(), String> {
    invoke_raw(cmd, to_js(args)?).await.map(|_| ()).map_err(err_text)
}

/// Call a command that returns raw bytes (`tauri::ipc::Response`), e.g. `read_file`.
pub async fn invoke_bytes<A: Serialize>(cmd: &str, args: &A) -> Result<js_sys::Uint8Array, String> {
    let v = invoke_raw(cmd, to_js(args)?).await.map_err(err_text)?;
    Ok(js_sys::Uint8Array::new(&v))
}

/// Subscribe to a backend event; the handler gets the event's `payload`. The listener lives
/// for the rest of the app (the closure is leaked on purpose, like the JS UI's listeners).
pub async fn listen<F: FnMut(JsValue) + 'static>(event: &str, mut handler: F) -> Result<(), String> {
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        let payload = js_sys::Reflect::get(&ev, &JsValue::from_str("payload")).unwrap_or(JsValue::NULL);
        handler(payload);
    });
    listen_raw(event, &cb).await.map_err(err_text)?;
    cb.forget();
    Ok(())
}

/// Empty argument object for commands without parameters.
#[derive(Serialize)]
pub struct NoArgs {}
