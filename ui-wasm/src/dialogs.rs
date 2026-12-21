//! Toast, modal dialogs and context menus (port of the UI primitives in `ui/util.js`).
//!
//! The state lives in thread-local signals created once in `init()` (before the app mounts, so
//! no component owner disposes them), which lets any code call `toast`, `modal` or
//! `context_menu` from async tasks and event handlers without a store handle. The `Overlays`
//! component renders it with the same markup and ids as the JS UI.

use std::collections::HashMap;
use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::util::{icon_view, oneshot, query, request_frame, timeout, Sender, Timer};

// ------------------------------------------------------------------ types

#[derive(Clone, Debug)]
pub enum FieldKind {
    Text,
    /// Text typed hidden (`<input type="password">`).
    Password,
    /// (value, label) pairs
    Select(Vec<(String, String)>),
    Checkbox,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub label: String,
    /// For checkboxes: "true" / "".
    pub value: String,
    pub kind: FieldKind,
}

impl Field {
    pub fn text(name: &str, label: &str, value: &str) -> Self {
        Field { name: name.into(), label: label.into(), value: value.into(), kind: FieldKind::Text }
    }
    pub fn password(name: &str, label: &str) -> Self {
        Field { name: name.into(), label: label.into(), value: String::new(), kind: FieldKind::Password }
    }
    pub fn select(name: &str, label: &str, value: &str, options: Vec<(String, String)>) -> Self {
        Field { name: name.into(), label: label.into(), value: value.into(), kind: FieldKind::Select(options) }
    }
    pub fn checkbox(name: &str, label: &str, on: bool) -> Self {
        Field { name: name.into(), label: label.into(), value: if on { "true".into() } else { String::new() }, kind: FieldKind::Checkbox }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Btn {
    pub label: String,
    /// `None` cancels (resolves the modal to `None`).
    pub value: Option<String>,
    pub primary: bool,
    pub danger: bool,
    pub start: bool,
}

impl Btn {
    pub fn cancel() -> Self {
        Btn { label: "Cancel".into(), ..Default::default() }
    }
    pub fn primary(label: &str, value: &str) -> Self {
        Btn { label: label.into(), value: Some(value.into()), primary: true, ..Default::default() }
    }
    pub fn plain(label: &str, value: &str) -> Self {
        Btn { label: label.into(), value: Some(value.into()), ..Default::default() }
    }
}

#[derive(Clone, Debug)]
pub struct ModalSpec {
    pub title: String,
    /// HTML (escape user text with `util::esc`), as in the JS modal.
    pub message: String,
    pub fields: Vec<Field>,
    pub buttons: Vec<Btn>,
}

impl ModalSpec {
    pub fn new(title: &str) -> Self {
        ModalSpec {
            title: title.into(),
            message: String::new(),
            fields: vec![],
            buttons: vec![Btn::cancel(), Btn::primary("OK", "ok")],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ModalResult {
    pub button: String,
    pub values: HashMap<String, String>,
}

impl ModalResult {
    pub fn text(&self, name: &str) -> String {
        self.values.get(name).cloned().unwrap_or_default()
    }
    pub fn flag(&self, name: &str) -> bool {
        self.values.get(name).is_some_and(|v| v == "true")
    }
}

#[derive(Clone)]
pub struct CtxItem {
    pub label: String,
    pub icon: &'static str,
    pub hint: &'static str,
    pub danger: bool,
    pub action: Rc<dyn Fn()>,
    pub sep: bool,
    /// Items of a submenu, shown on hover or focus.
    pub sub: Vec<CtxItem>,
}

impl CtxItem {
    pub fn new(label: &str, icon: &'static str, action: impl Fn() + 'static) -> Self {
        CtxItem { label: label.into(), icon, hint: "", danger: false, action: Rc::new(action), sep: false, sub: Vec::new() }
    }
    pub fn hint(mut self, h: &'static str) -> Self {
        self.hint = h;
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn sep() -> Self {
        CtxItem { label: String::new(), icon: "", hint: "", danger: false, action: Rc::new(|| {}), sep: true, sub: Vec::new() }
    }
    pub fn submenu(label: &str, icon: &'static str, sub: Vec<CtxItem>) -> Self {
        CtxItem { sub, ..CtxItem::new(label, icon, || {}) }
    }
}

#[derive(Clone)]
struct ModalState {
    spec: ModalSpec,
    values: Vec<RwSignal<String>>,
    done: Rc<std::cell::RefCell<Option<Sender<Option<ModalResult>>>>>,
}

#[derive(Clone)]
struct MenuState {
    x: f64,
    y: f64,
    items: Vec<CtxItem>,
}

#[derive(Clone, Copy)]
struct Ui {
    toast_text: RwSignal<String>,
    toast_class: RwSignal<String>,
    modal: RwSignal<Option<ModalState>, LocalStorage>,
    menu: RwSignal<Option<MenuState>, LocalStorage>,
}

thread_local! {
    static UI: std::cell::OnceCell<Ui> = const { std::cell::OnceCell::new() };
    static TOAST_TIMER: Timer = Timer::new();
}

/// Create the signals. Call once from `main` before mounting.
pub fn init() {
    UI.with(|c| {
        c.get_or_init(|| Ui {
            toast_text: RwSignal::new(String::new()),
            toast_class: RwSignal::new(String::new()),
            modal: RwSignal::new_local(None),
            menu: RwSignal::new_local(None),
        });
    });
}

fn ui() -> Ui {
    UI.with(|c| *c.get().expect("dialogs::init() not called"))
}

// ------------------------------------------------------------------ toast

/// `toast(msg, "info" | "error")`.
pub fn toast(msg: impl AsRef<str>, kind: &str) {
    let u = ui();
    u.toast_text.set(msg.as_ref().to_string());
    u.toast_class.set(format!("show {kind}"));
    let ms = if kind == "error" { 5000 } else { 2600 };
    TOAST_TIMER.with(|t| t.set(ms, move || u.toast_class.set(String::new())));
}

// ------------------------------------------------------------------ modal

/// Generic modal (`util.js::modal`). Resolves to `None` when cancelled.
pub async fn modal(spec: ModalSpec) -> Option<ModalResult> {
    let u = ui();
    // Replace a dialog that is still open (resolves it as cancelled).
    if let Some(old) = u.modal.get_untracked() {
        let tx = old.done.borrow_mut().take();
        if let Some(tx) = tx {
            tx.send(None);
        }
    }
    let (tx, rx) = oneshot();
    let values = spec.fields.iter().map(|f| RwSignal::new(f.value.clone())).collect();
    u.modal.set(Some(ModalState { spec, values, done: Rc::new(std::cell::RefCell::new(Some(tx))) }));
    timeout(0, focus_first_field);
    rx.await
}

fn focus_first_field() {
    if let Some(first) = query(".modal input:not([type=\"checkbox\"])") {
        if let Ok(inp) = first.dyn_into::<web_sys::HtmlInputElement>() {
            let _ = inp.focus();
            // Select the name without its extension.
            let v = inp.value();
            let end = match v.rfind('.') {
                Some(i) if i > 0 => v[..i].encode_utf16().count(),
                _ => v.encode_utf16().count(),
            };
            let _ = inp.set_selection_range(0, end as u32);
        }
    } else if let Some(p) = query(".modal .primary") {
        if let Ok(h) = p.dyn_into::<web_sys::HtmlElement>() {
            let _ = h.focus();
        }
    }
}

pub fn modal_open() -> bool {
    ui().modal.get_untracked().is_some()
}

fn finish_modal(btn: Option<&Btn>) {
    let u = ui();
    let Some(state) = u.modal.get_untracked() else { return };
    let result = btn.and_then(|b| b.value.clone()).map(|button| {
        let mut values = HashMap::new();
        for (f, v) in state.spec.fields.iter().zip(&state.values) {
            values.insert(f.name.clone(), v.get_untracked());
        }
        ModalResult { button, values }
    });
    u.modal.set(None);
    let tx = state.done.borrow_mut().take();
    if let Some(tx) = tx {
        tx.send(result);
    }
}

/// Esc: cancel the open modal (called by the global key handler).
pub fn cancel_modal() {
    finish_modal(None);
}

pub async fn prompt_text(title: &str, label: &str, value: &str) -> Option<String> {
    let mut spec = ModalSpec::new(title);
    spec.fields = vec![Field::text("v", label, value)];
    modal(spec).await.map(|r| r.text("v").trim().to_string())
}

pub async fn confirm_box(title: &str, message: &str, ok_label: &str, danger: bool) -> bool {
    let mut spec = ModalSpec::new(title);
    spec.message = crate::util::esc(message);
    spec.buttons = vec![Btn::cancel(), Btn { label: ok_label.into(), value: Some("ok".into()), primary: true, danger, start: false }];
    modal(spec).await.is_some()
}

// ------------------------------------------------------------------ context menu

pub fn context_menu(x: f64, y: f64, items: Vec<CtxItem>) {
    let u = ui();
    u.menu.set(Some(MenuState { x, y, items }));
    // Keep the menu inside the window once its size is known.
    request_frame(move || {
        let Some(el) = query("#ctx-menu").and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
        let r = el.get_bounding_client_rect();
        let win = web_sys::window().unwrap();
        let (iw, ih) = (
            win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
            win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
        );
        let left = x.min(iw - r.width() - 6.0);
        let _ = el.style().set_property("left", &format!("{left}px"));
        // No room for a submenu on the right: open it on the left.
        let _ = el.class_list().toggle_with_force("sub-left", left + r.width() + 190.0 > iw);
        let _ = el.style().set_property("top", &format!("{}px", y.min(ih - r.height() - 6.0)));
    });
}

pub fn close_menu() {
    let u = ui();
    if u.menu.get_untracked().is_some() {
        u.menu.set(None);
    }
}

pub fn menu_open() -> bool {
    ui().menu.get_untracked().is_some()
}

// ------------------------------------------------------------------ rendering

#[component]
pub fn Overlays() -> impl IntoView {
    let u = ui();

    // Close the context menu on a mousedown outside it.
    let h = leptos::leptos_dom::helpers::window_event_listener_untyped("mousedown", move |e| {
        if u.menu.get_untracked().is_none() {
            return;
        }
        let inside = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|el| el.closest("#ctx-menu").ok().flatten().is_some());
        if !inside {
            u.menu.set(None);
        }
    });
    on_cleanup(move || h.remove());

    view! {
        <div id="modal-root">{move || u.modal.get().map(|m| view! { <ModalView state=m/> })}</div>
        <div id="toast" class=move || u.toast_class.get()>{move || u.toast_text.get()}</div>
        {move || u.menu.get().map(|m| view! { <MenuView state=m/> })}
    }
}

#[component]
fn ModalView(state: ModalState) -> impl IntoView {
    let spec = state.spec.clone();
    let primary = spec.buttons.iter().find(|b| b.primary).cloned();
    let fields = spec
        .fields
        .iter()
        .cloned()
        .zip(state.values.iter().copied())
        .map(|(f, val)| {
            let label = f.label.clone();
            let name = f.name.clone();
            match f.kind {
                FieldKind::Select(opts) => {
                    let cur = f.value.clone();
                    view! {
                        <label>{label}
                            <select name=name on:change=move |ev| val.set(event_target_value(&ev))>
                                {opts.into_iter().map(|(v, l)| { let sel = v == cur; view! { <option value=v selected=sel>{l}</option> } }).collect_view()}
                            </select>
                        </label>
                    }
                    .into_any()
                }
                FieldKind::Checkbox => view! {
                    <label class="check-row">
                        <input type="checkbox" name=name checked=!f.value.is_empty()
                            on:change=move |ev| val.set(if event_target_checked(&ev) { "true".into() } else { String::new() })/>
                        <span>{label}</span>
                    </label>
                }
                .into_any(),
                FieldKind::Password => view! {
                    <label>{label}
                        <input type="password" name=name autocomplete="off"
                            on:input=move |ev| val.set(event_target_value(&ev))/>
                    </label>
                }
                .into_any(),
                FieldKind::Text => view! {
                    <label>{label}
                        <input name=name prop:value=f.value.clone() autocomplete="off" spellcheck="false"
                            on:input=move |ev| val.set(event_target_value(&ev))/>
                    </label>
                }
                .into_any(),
            }
        })
        .collect_view();
    let buttons = spec
        .buttons
        .iter()
        .cloned()
        .map(|b| {
            let b2 = b.clone();
            let is_primary = b.primary;
            view! {
                <button type=if is_primary { "submit" } else { "button" } class="btn"
                    class:primary=b.primary class:danger=b.danger class:start=b.start
                    on:click=move |ev| { if !b2.primary { ev.prevent_default(); finish_modal(Some(&b2)); } }>
                    {b.label.clone()}
                </button>
            }
        })
        .collect_view();
    let msg = spec.message.clone();
    view! {
        <div class="modal-backdrop" on:mousedown=move |ev| {
            if ev.target() == ev.current_target() { finish_modal(None); }
        }>
            <form class="modal" on:submit=move |ev: web_sys::SubmitEvent| {
                ev.prevent_default();
                finish_modal(primary.as_ref());
            }>
                <h2>{spec.title.clone()}</h2>
                {(!msg.is_empty()).then(|| view! { <p class="modal-msg" inner_html=msg></p> })}
                {fields}
                <div class="modal-actions">{buttons}</div>
            </form>
        </div>
    }
}

#[component]
fn MenuView(state: MenuState) -> impl IntoView {
    view! {
        <div class="ctx-menu" id="ctx-menu" style=format!("left:{}px;top:{}px", state.x, state.y)>{menu_items(state.items)}</div>
    }
}

fn menu_items(items: Vec<CtxItem>) -> Vec<AnyView> {
    items
        .into_iter()
        .map(|it| {
            if it.sep {
                return view! { <div class="ctx-sep"></div> }.into_any();
            }
            let action = it.action.clone();
            let icon = if it.icon.is_empty() {
                view! { <span class="ic"></span> }.into_any()
            } else {
                icon_view(it.icon, "").into_any()
            };
            let hint = it.hint;
            if !it.sub.is_empty() {
                return view! {
                    <div class="ctx-sub">
                        <button class="ctx-item" aria-haspopup="menu">
                            {icon}<span>{it.label.clone()}</span>{icon_view("chevron", "")}
                        </button>
                        <div class="ctx-menu ctx-flyout">{menu_items(it.sub)}</div>
                    </div>
                }
                .into_any();
            }
            view! {
                <button class="ctx-item" class:danger=it.danger on:click=move |_| { close_menu(); action(); }>
                    {icon}<span>{it.label.clone()}</span>
                    {(!hint.is_empty()).then(|| view! { <kbd>{hint}</kbd> })}
                </button>
            }
            .into_any()
        })
        .collect()
}
