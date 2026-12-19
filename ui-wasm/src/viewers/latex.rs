//! LaTeX notes (port of `ui/latex.js`): a source editor with syntax highlighting on the left and
//! the compiled PDF on the right, plus a read-only compiled view. OWNER: pdf-latex agent.
//!
//! Compilation runs in Rust (`latex_compile`) on a private copy of the buffer, so the PDF updates
//! without saving. The highlighter overlay and its WebKit line-pitch rules are described in the
//! comments of `Ed::init` (and in CLAUDE.md): no soft wrap while colouring, probe-measured line
//! pitch, `fit_height` removes sub-pixel drift, "Wrap" shows the plain textarea.
//!
//! Files: `latex_hl.rs` (tokenizer + incremental overlay), `latex_keys.rs` (toolbar snippets and
//! key handling), `latex_ui.rs` (toast, confirm, status chip, problems panel), `pdf.rs` (PDF pane).
//! They are declared here with `#[path]` because `viewers/mod.rs` is not ours to edit.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use leptos::html;
use leptos::leptos_dom::helpers::{set_timeout_with_handle, window_event_listener_untyped, TimeoutHandle};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Deserialize;
use serde_json::json;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlTextAreaElement};

#[path = "latex_hl.rs"]
mod latex_hl;
#[path = "latex_keys.rs"]
mod latex_keys;
#[path = "latex_ui.rs"]
mod latex_ui;

use super::common::TextareaFinder;
use super::pdf::{pdf_api, PdfHandle, PdfSurface};
use super::{FindCount, LocalFuture, ViewerApi, ViewerCtx};
use crate::tauri::{invoke, invoke_bytes, invoke_unit, NoArgs};
use crate::util::{base_name, icon, storage_get, storage_set};
use latex_hl::Highlighter;
use latex_keys::{apply_tool, handle_edit_key, line_of, line_start_offset, Caret, Edit, KeyAction, LATEX_TOOLS};
use latex_ui::{confirm_box, toast, Chip, Diag, Problems, ProblemsPanel};

/// ms after the last keystroke before a quick compile.
const QUICK_DELAY: u64 = 900;

const FIRST_RUN_TEXT: &str = "Downloading LaTeX packages (first time only, may take a few minutes)…";

// ------------------------------------------------------------------ backend types

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct CompileResult {
    ok: bool,
    cancelled: bool,
    job: String,
    engine: String,
    ms: u64,
    has_pdf: bool,
    main: String,
    redirected: bool,
    diagnostics: Vec<Diag>,
    log: String,
    notice: Option<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct PdfLoc {
    page: u32,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct SourceLoc {
    path: String,
    line: u32,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
struct ExportResult {
    path: String,
    written: bool,
}

thread_local! {
    /// Asked once per app session (`latex_first_run`); Some(false) once Tectonic has run.
    static FIRST_RUN: Cell<Option<bool>> = const { Cell::new(None) };
}

async fn first_run_pending() -> bool {
    if let Some(v) = FIRST_RUN.with(|f| f.get()) {
        return v;
    }
    let v = invoke::<_, bool>("latex_first_run", &NoArgs {}).await.unwrap_or(false);
    FIRST_RUN.with(|f| f.set(Some(v)));
    v
}

fn first_run_done() {
    FIRST_RUN.with(|f| f.set(Some(false)));
}

async fn load_pdf(pdf: &PdfHandle, job: &str) -> Result<(), String> {
    let bytes = invoke_bytes("latex_pdf", &json!({ "job": job })).await?;
    pdf.reload(&bytes).await.map(|_| ())
}

/// Current job id and main file of the last compile.
#[derive(Clone, Default)]
struct JobState {
    job: Option<String>,
    main: String,
    redirected: bool,
}

fn request_frame(f: impl FnOnce() + 'static) {
    let cb = Closure::once_into_js(f);
    if let Some(w) = web_sys::window() {
        let _ = w.request_animation_frame(cb.unchecked_ref());
    }
}

fn cancel_job(job: Option<String>) {
    if let Some(job) = job {
        spawn_local(async move {
            let _ = invoke_unit("latex_cancel", &json!({ "job": job })).await;
        });
    }
}

/// "Export PDF" button of the preview toolbar.
fn export_button(root: u32, state: Rc<RefCell<JobState>>, disabled: RwSignal<bool>) -> impl IntoView {
    let on_click = move |_| {
        let (job, main) = {
            let s = state.borrow();
            (s.job.clone(), s.main.clone())
        };
        let Some(job) = job else { return };
        spawn_local(async move {
            let run = async {
                let mut r: ExportResult = invoke("latex_export", &json!({ "root": root, "main": main, "job": job, "overwrite": false })).await?;
                if !r.written {
                    let ok = confirm_box("Replace PDF?", &format!("“{}” already exists. Replace it with the compiled PDF?", r.path), "Replace").await;
                    if !ok {
                        return Ok(None);
                    }
                    r = invoke("latex_export", &json!({ "root": root, "main": main, "job": job, "overwrite": true })).await?;
                }
                Ok::<_, String>(Some(r.path))
            };
            match run.await {
                Ok(Some(p)) => toast(&format!("Exported {p}"), "info"),
                Ok(None) => {}
                Err(e) => toast(&format!("Export failed: {e}"), "error"),
            }
        });
    };
    view! {
        <button class="btn small" title="Save the PDF next to the .tex file" disabled=move || disabled.get() on:click=on_click>
            <span inner_html=icon("import", "")></span>
            <span>"Export PDF"</span>
        </button>
    }
}

/// SyncTeX: Ctrl+click in the PDF -> source location (capture phase on the preview element).
/// Returns the function that removes the listener.
fn wire_inverse_search(
    host: &web_sys::Element,
    root: u32,
    pdf: PdfHandle,
    get_job: Rc<dyn Fn() -> Option<String>>,
    on_location: Rc<dyn Fn(SourceLoc)>,
) -> Box<dyn FnOnce()> {
    let cb = Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |e: web_sys::MouseEvent| {
        if !(e.ctrl_key() || e.meta_key()) {
            return;
        }
        let Some(job) = get_job() else { return };
        let Some(target) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let Some((page, x, y)) = pdf.inverse_at(e.client_x() as f64, e.client_y() as f64, &target) else { return };
        e.prevent_default();
        e.stop_propagation();
        let on_location = on_location.clone();
        spawn_local(async move {
            match invoke::<_, Option<SourceLoc>>("latex_inverse", &json!({ "root": root, "job": job, "page": page, "x": x, "y": y })).await {
                Ok(Some(loc)) => on_location(loc),
                Ok(None) => toast("No source line found there", "info"),
                Err(err) => toast(&err, "error"),
            }
        });
    });
    let _ = host.add_event_listener_with_callback_and_bool("click", cb.as_ref().unchecked_ref(), true);
    let host = host.clone();
    Box::new(move || {
        let _ = host.remove_event_listener_with_callback_and_bool("click", cb.as_ref().unchecked_ref(), true);
    })
}

/// SyncTeX: show a source line in the PDF and flash a marker there.
async fn forward_search(root: u32, pdf: &PdfHandle, job: &str, path: &str, line: u32) {
    let loc = match invoke::<_, Option<PdfLoc>>("latex_forward", &json!({ "root": root, "job": job, "path": path, "line": line })).await {
        Ok(l) => l,
        Err(e) => {
            toast(&e, "error");
            return;
        }
    };
    match loc {
        None => toast("This line has no position in the PDF", "info"),
        Some(l) => {
            pdf.show_location(l.page, l.x, l.y, l.width, l.height);
        }
    }
}

// ------------------------------------------------------------------ view mode

struct ViewState {
    ctx: ViewerCtx,
    path: RefCell<String>,
    job: Rc<RefCell<JobState>>,
    destroyed: Cell<bool>,
    pdf: PdfHandle,
    chip: Chip,
    problems: Problems,
    export_disabled: RwSignal<bool>,
    cleanup: RefCell<Vec<Box<dyn FnOnce()>>>,
}

impl ViewState {
    async fn run(self: Rc<Self>) {
        let first = first_run_pending().await;
        self.chip.set("busy", if first { FIRST_RUN_TEXT } else { "Compiling…" });
        let path = self.path.borrow().clone();
        let r: Result<CompileResult, String> = async {
            let content: String = invoke("read_text", &json!({ "root": self.ctx.root, "path": path })).await?;
            invoke("latex_compile", &json!({ "root": self.ctx.root, "path": path, "content": content, "full": true })).await
        }
        .await;
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                if self.destroyed.get() {
                    return;
                }
                self.chip.set("fail", "Failed");
                self.problems.show(vec![Diag::error(e.clone())], "");
                self.pdf.set_placeholder(&e);
                return;
            }
        };
        if r.engine == "tectonic" {
            first_run_done();
        }
        if self.destroyed.get() || r.cancelled {
            return;
        }
        *self.job.borrow_mut() = JobState { job: Some(r.job.clone()), main: r.main.clone(), redirected: r.redirected };
        self.problems.show(r.diagnostics.clone(), &r.log);
        if r.has_pdf {
            if let Err(e) = load_pdf(&self.pdf, &r.job).await {
                self.pdf.set_placeholder(&e);
            }
            self.export_disabled.try_set(false);
        } else {
            self.pdf.set_placeholder("No PDF — see the problems below.");
        }
        self.chip.set(if r.ok { "ok" } else { "fail" }, &format!("{} · {:.1}s", r.engine, r.ms as f64 / 1000.0));
    }

    fn destroy(&self) {
        self.destroyed.set(true);
        for f in self.cleanup.borrow_mut().drain(..) {
            f();
        }
        cancel_job(self.job.borrow().job.clone());
        self.pdf.destroy();
    }
}

/// Read-only compiled view of a `.tex` file (latex.js `latexView`).
#[component]
pub fn LatexView(ctx: ViewerCtx) -> impl IntoView {
    let pdf = PdfHandle::new();
    pdf.set_on_find(ctx.on_find_count.clone());
    pdf.set_placeholder("Compiling…");
    let st = Rc::new(ViewState {
        path: RefCell::new(ctx.path.clone()),
        ctx: ctx.clone(),
        job: Rc::new(RefCell::new(JobState { main: ctx.path.clone(), ..Default::default() })),
        destroyed: Cell::new(false),
        pdf: pdf.clone(),
        chip: Chip::new(),
        problems: Problems::new(),
        export_disabled: RwSignal::new(true),
        cleanup: RefCell::new(Vec::new()),
    });

    let mut api = pdf_api(&pdf);
    api.can_edit = true;
    {
        let st = st.clone();
        api.set_path = Some(Rc::new(move |p| *st.path.borrow_mut() = p));
    }
    (ctx.register)(api);

    let preview_ref = NodeRef::<html::Div>::new();
    let extra: Rc<dyn Fn() -> AnyView> = {
        let st = st.clone();
        Rc::new(move || {
            let recompile = {
                let st = st.clone();
                move |_| {
                    spawn_local(st.clone().run());
                }
            };
            view! {
                {st.chip.view()}
                <button class="icon-btn" title="Recompile" inner_html=icon("refresh", "") on:click=recompile></button>
                {export_button(st.ctx.root, st.job.clone(), st.export_disabled)}
            }
            .into_any()
        })
    };

    let on_pick: Rc<dyn Fn(Diag)> = {
        let st = st.clone();
        Rc::new(move |d: Diag| {
            if let Some(line) = d.line {
                let path = d.path.clone().unwrap_or_else(|| st.path.borrow().clone());
                (st.ctx.open_file)(path, Some(line));
            }
        })
    };

    {
        let st = st.clone();
        preview_ref.on_load(move |el| {
            let s2 = st.clone();
            let off = wire_inverse_search(
                &el,
                st.ctx.root,
                st.pdf.clone(),
                Rc::new(move || s2.job.borrow().job.clone()),
                Rc::new({
                    let st = st.clone();
                    move |loc: SourceLoc| (st.ctx.open_file)(loc.path, Some(loc.line))
                }),
            );
            st.cleanup.borrow_mut().push(off);
        });
    }
    spawn_local(st.clone().run());

    let st_c: StoredValue<Rc<ViewState>, LocalStorage> = StoredValue::new_local(st.clone());
    on_cleanup(move || st_c.with_value(|s| s.destroy()));

    view! {
        <div class="tex-view">
            <div class="tex-view-pdf" node_ref=preview_ref>
                <PdfSurface handle=pdf.clone() compact=true extra=extra/>
            </div>
            <ProblemsPanel state=st.problems on_pick=on_pick/>
        </div>
    }
}

// ------------------------------------------------------------------ edit mode

struct Last {
    content: String,
    full: bool,
    settled: bool,
}

struct EdState {
    path: String,
    original: String,
    last: Option<Last>,
    seq: u32,
    has_pdf: bool,
    geom_key: String,
}

struct Ed {
    ctx: ViewerCtx,
    pdf: PdfHandle,
    job: Rc<RefCell<JobState>>,
    st: RefCell<EdState>,
    wrap_ref: NodeRef<html::Div>,
    area_ref: NodeRef<html::Div>,
    hl_ref: NodeRef<html::Div>,
    hl_lines_ref: NodeRef<html::Div>,
    ta_ref: NodeRef<html::Textarea>,
    probe_ref: NodeRef<html::Textarea>,
    preview_ref: NodeRef<html::Div>,
    hlr: RefCell<Option<Highlighter>>,
    timer: RefCell<Option<TimeoutHandle>>,
    hl_queued: Cell<bool>,
    destroyed: Cell<bool>,
    inited: Cell<bool>,
    cleanup: RefCell<Vec<Box<dyn FnOnce()>>>,
    chip: Chip,
    problems: Problems,
    export_disabled: RwSignal<bool>,
    wrap_on: RwSignal<bool>,
}

fn px(s: &str) -> f64 {
    s.trim_end_matches("px").parse::<f64>().unwrap_or(0.0)
}

impl Ed {
    fn ta(&self) -> Option<HtmlTextAreaElement> {
        self.ta_ref.get_untracked()
    }

    fn is_wrapping(&self) -> bool {
        self.wrap_on.get_untracked()
    }

    fn value16(ta: &HtmlTextAreaElement) -> Vec<u16> {
        ta.value().encode_utf16().collect()
    }

    fn selection(ta: &HtmlTextAreaElement) -> (usize, usize) {
        let s = ta.selection_start().ok().flatten().unwrap_or(0) as usize;
        let e = ta.selection_end().ok().flatten().unwrap_or(0) as usize;
        (s, e)
    }

    // --- highlighting overlay

    /// Stretch the overlay's lines by the tiny factor that makes their total height equal the
    /// textarea's (both have a uniform pitch, so every line then lines up).
    fn fit_height(&self) {
        let (Some(ta), Some(lines)) = (self.ta(), self.hl_lines_ref.get_untracked()) else { return };
        let Some(cs) = web_sys::window().and_then(|w| w.get_computed_style(&ta).ok().flatten()) else { return };
        let pad = |name: &str| px(&cs.get_property_value(name).unwrap_or_default());
        let ta_content = ta.scroll_height() as f64 - pad("padding-top") - pad("padding-bottom");
        let last_h = lines.last_element_child().and_then(|e| e.dyn_into::<HtmlElement>().ok()).map_or(0, |e| e.offset_height());
        let hl_content = (lines.unchecked_ref::<HtmlElement>().offset_height() - last_h) as f64;
        let k = if hl_content > 0.0 { ta_content / hl_content } else { 1.0 };
        let style = lines.unchecked_ref::<HtmlElement>().style();
        if (k - 1.0).abs() < 0.02 {
            let _ = style.set_property("transform", &format!("scaleY({k})"));
        } else {
            let _ = style.set_property("transform", "");
        }
    }

    fn sync_scroll(&self) {
        if let (Some(ta), Some(hl)) = (self.ta(), self.hl_ref.get_untracked()) {
            hl.set_scroll_top(ta.scroll_top());
            hl.set_scroll_left(ta.scroll_left());
        }
    }

    fn paint(&self) {
        self.hl_queued.set(false);
        let Some(ta) = self.ta() else { return };
        if let Some(h) = self.hlr.borrow_mut().as_mut() {
            h.update(&ta.value());
        }
        self.fit_height();
        self.sync_scroll();
    }

    fn queue_paint(self: &Rc<Self>) {
        if self.hl_queued.get() || self.is_wrapping() {
            return;
        }
        self.hl_queued.set(true);
        let me = self.clone();
        request_frame(move || me.paint());
    }

    /// Measure the textarea's real line pitch with a hidden probe textarea.
    fn calibrate(&self) {
        let (Some(probe), Some(hl)) = (self.probe_ref.get_untracked(), self.hl_ref.get_untracked()) else { return };
        probe.set_value(&format!("{}a", "a\n".repeat(99)));
        let h100 = probe.scroll_height() as f64;
        probe.set_value(&format!("{}a", "a\n".repeat(999)));
        let pitch = (probe.scroll_height() as f64 - h100) / 900.0;
        probe.set_value("");
        if pitch <= 0.0 || pitch.is_nan() {
            return;
        }
        let style = hl.unchecked_ref::<HtmlElement>().style();
        let _ = style.set_property("line-height", &format!("{pitch}px"));
        let _ = style.set_property("--tex-lh", &format!("{pitch}px"));
    }

    fn sync_geometry(&self) {
        let (Some(ta), Some(hl)) = (self.ta(), self.hl_ref.get_untracked()) else { return };
        if !ta.is_connected() {
            return;
        }
        let Some(cs) = web_sys::window().and_then(|w| w.get_computed_style(&ta).ok().flatten()) else { return };
        let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
        let key = format!(
            "{dpr}|{}|{}|{}",
            cs.get_property_value("font-size").unwrap_or_default(),
            cs.get_property_value("line-height").unwrap_or_default(),
            cs.get_property_value("font-family").unwrap_or_default()
        );
        let changed = {
            let mut st = self.st.borrow_mut();
            let c = st.geom_key != key;
            if c {
                st.geom_key = key;
            }
            c
        };
        if changed {
            self.calibrate();
        }
        // Same viewport as the textarea's client area, so both scroll the same distance.
        let style = hl.unchecked_ref::<HtmlElement>().style();
        let _ = style.set_property("right", &format!("{}px", ta.offset_width() - ta.client_width()));
        let _ = style.set_property("bottom", &format!("{}px", ta.offset_height() - ta.client_height()));
        self.fit_height();
        self.sync_scroll();
    }

    fn set_wrap(self: &Rc<Self>, on: bool) {
        self.wrap_on.set(on);
        storage_set("ndTexWrap", if on { "1" } else { "0" });
        if !on {
            let me = self.clone();
            request_frame(move || {
                me.paint();
                me.sync_geometry();
            });
        }
    }

    fn goto_line(&self, line: u32) {
        let Some(ta) = self.ta() else { return };
        let v = Self::value16(&ta);
        let off = line_start_offset(&v, line);
        let end = v[off.min(v.len())..].iter().position(|u| *u == b'\n' as u16).map_or(v.len(), |p| off + p);
        let fo = web_sys::FocusOptions::new();
        fo.set_prevent_scroll(true);
        let _ = ta.focus_with_options(&fo);
        let _ = ta.set_selection_range(off as u32, end as u32);
        let lh = web_sys::window()
            .and_then(|w| w.get_computed_style(&ta).ok().flatten())
            .and_then(|cs| cs.get_property_value("line-height").ok())
            .map(|s| px(&s))
            .filter(|p| *p > 0.0)
            .unwrap_or(22.0);
        // Measure the real offset of the line through the overlay.
        let top = if self.is_wrapping() {
            (line as f64 - 1.0) * lh
        } else {
            self.hlr
                .borrow()
                .as_ref()
                .and_then(|h| h.line_el(line))
                .and_then(|e| e.dyn_into::<HtmlElement>().ok())
                .map_or((line as f64 - 1.0) * lh, |e| e.offset_top() as f64)
        };
        ta.set_scroll_top((top - ta.client_height() as f64 * 0.35).max(0.0) as i32);
    }

    // --- editing

    fn apply_edit(&self, ta: &HtmlTextAreaElement, e: &Edit) {
        let mode = match e.caret {
            Caret::End => "end",
            Caret::Start => "start",
        };
        let _ = ta.set_range_text_with_start_and_end_and_mode(&e.text, e.start as u32, e.end as u32, mode);
        if let Some((a, b)) = e.select {
            let _ = ta.set_selection_range(a as u32, b as u32);
        }
    }

    fn apply_tool_idx(self: &Rc<Self>, idx: usize) {
        let Some(ta) = self.ta() else { return };
        let Some(t) = LATEX_TOOLS.get(idx) else { return };
        let v = Self::value16(&ta);
        let (s, e) = Self::selection(&ta);
        let edit = apply_tool(&v, s, e, t);
        self.apply_edit(&ta, &edit);
        let _ = ta.focus();
        self.on_input();
    }

    fn on_input(self: &Rc<Self>) {
        let Some(ta) = self.ta() else { return };
        (self.ctx.on_dirty)(ta.value() != self.st.borrow().original);
        self.queue_paint();
        self.clear_timer();
        // A chapter compiled through its root only changes the PDF once saved.
        if !self.job.borrow().redirected {
            let me = self.clone();
            let t = set_timeout_with_handle(
                move || {
                    spawn_local(async move { me.compile(false).await });
                },
                Duration::from_millis(QUICK_DELAY),
            )
            .ok();
            *self.timer.borrow_mut() = t;
        }
    }

    fn clear_timer(&self) {
        if let Some(t) = self.timer.borrow_mut().take() {
            t.clear();
        }
    }

    fn on_keydown(self: &Rc<Self>, e: web_sys::KeyboardEvent) {
        let Some(ta) = self.ta() else { return };
        let modk = e.ctrl_key() || e.meta_key();
        let key = e.key();
        if modk && key == "Enter" {
            e.prevent_default();
            e.stop_propagation();
            let me = self.clone();
            spawn_local(async move { me.compile(true).await });
            return;
        }
        if modk && !e.shift_key() && key.to_lowercase() == "j" {
            e.prevent_default();
            self.sync_to_pdf();
            return;
        }
        if modk && !e.shift_key() && !e.alt_key() {
            let lower = key.to_lowercase();
            let mut it = lower.chars();
            if let (Some(c), None) = (it.next(), it.next()) {
                if let Some(idx) = LATEX_TOOLS.iter().position(|t| t.key == Some(c)) {
                    e.prevent_default();
                    e.stop_propagation();
                    self.apply_tool_idx(idx);
                }
            }
            return;
        }
        let v = Self::value16(&ta);
        let (s, en) = Self::selection(&ta);
        match handle_edit_key(&key, modk || e.alt_key(), &v, s, en) {
            KeyAction::None => {}
            KeyAction::Move(p) => {
                e.prevent_default();
                let _ = ta.set_selection_range(p as u32, p as u32);
            }
            KeyAction::Edit(edit) => {
                e.prevent_default();
                self.apply_edit(&ta, &edit);
                self.on_input();
            }
        }
    }

    fn sync_to_pdf(self: &Rc<Self>) {
        let Some(job) = self.job.borrow().job.clone() else { return };
        let Some(ta) = self.ta() else { return };
        let (s, _) = Self::selection(&ta);
        let line = line_of(&Self::value16(&ta), s);
        let path = self.st.borrow().path.clone();
        let (root, pdf) = (self.ctx.root, self.pdf.clone());
        spawn_local(async move { forward_search(root, &pdf, &job, &path, line).await });
    }

    // --- compile

    async fn compile(self: Rc<Self>, full: bool) {
        self.clear_timer();
        let my = {
            let mut st = self.st.borrow_mut();
            st.seq += 1;
            st.seq
        };
        let Some(ta) = self.ta() else { return };
        let content = ta.value();
        let first = first_run_pending().await;
        self.chip.set("busy", if first { FIRST_RUN_TEXT } else if full { "Compiling…" } else { "Updating…" });
        let path = self.st.borrow().path.clone();
        let res: Result<CompileResult, String> =
            invoke("latex_compile", &json!({ "root": self.ctx.root, "path": path, "content": content, "full": full })).await;
        let r = match res {
            Ok(r) => r,
            Err(e) => {
                if self.destroyed.get() || my != self.st.borrow().seq {
                    return;
                }
                self.chip.set("fail", "Can't compile");
                self.problems.show(vec![Diag::error(e.clone())], "");
                if !self.st.borrow().has_pdf {
                    self.pdf.set_placeholder(&e);
                }
                return;
            }
        };
        if r.engine == "tectonic" {
            first_run_done();
        }
        if self.destroyed.get() || my != self.st.borrow().seq || r.cancelled {
            return;
        }
        *self.job.borrow_mut() = JobState { job: Some(r.job.clone()), main: r.main.clone(), redirected: r.redirected };
        let settled = r.ok && !r.diagnostics.iter().any(|d| d.message.contains("undefined") || d.message.contains("Rerun"));
        self.st.borrow_mut().last = Some(Last { content, full, settled });
        if let Some(n) = &r.notice {
            (self.ctx.set_status)(n.clone());
        }
        self.problems.show(r.diagnostics.clone(), &r.log);
        let cur = self.st.borrow().path.clone();
        let error_lines: HashSet<u32> = r
            .diagnostics
            .iter()
            .filter(|d| d.severity == "error" && d.path.as_ref().is_none_or(|p| *p == cur))
            .filter_map(|d| d.line)
            .collect();
        if let Some(h) = self.hlr.borrow_mut().as_mut() {
            h.set_errors(error_lines);
        }
        let has_pdf = self.st.borrow().has_pdf;
        if r.has_pdf && (r.ok || !has_pdf) {
            match load_pdf(&self.pdf, &r.job).await {
                Ok(()) => {
                    self.st.borrow_mut().has_pdf = true;
                    self.export_disabled.try_set(false);
                }
                Err(e) => {
                    if !self.st.borrow().has_pdf {
                        self.pdf.set_placeholder(&e);
                    }
                }
            }
        } else if !r.has_pdf && !has_pdf {
            self.pdf.set_placeholder("No PDF yet — fix the problems on the left.");
        }
        if self.destroyed.get() || my != self.st.borrow().seq {
            return;
        }
        let secs = format!("{:.1}s", r.ms as f64 / 1000.0);
        let where_ = if r.redirected { format!(" · {}", base_name(&r.main)) } else { String::new() };
        self.chip.set(if r.ok { "ok" } else { "fail" }, &format!("{}{where_} · {secs}", r.engine));
        self.chip.title.try_set(if r.redirected {
            format!("Compiled the root file {} (saved version). Changes here are compiled when you save.", r.main)
        } else {
            String::new()
        });
    }

    async fn save(self: Rc<Self>) -> Result<bool, String> {
        let ta = self.ta().ok_or("editor is closed")?;
        let content = ta.value();
        let path = self.st.borrow().path.clone();
        invoke_unit("write_text", &json!({ "root": self.ctx.root, "path": path, "content": content })).await?;
        self.st.borrow_mut().original = content.clone();
        (self.ctx.on_dirty)(ta.value() != content);
        // Skip the full compile when the quick one already settled this exact text.
        let skip = {
            let st = self.st.borrow();
            st.last.as_ref().is_some_and(|l| l.content == content && (l.full || l.settled))
        };
        if !skip || self.job.borrow().redirected {
            let me = self.clone();
            spawn_local(async move { me.compile(true).await });
        }
        Ok(true)
    }

    // --- lifecycle

    /// Runs once after the editor is in the document (needs layout for the geometry probes).
    fn init(self: &Rc<Self>, tries: u32) {
        if self.destroyed.get() || self.inited.get() {
            return;
        }
        let (Some(ta), Some(lines), Some(preview)) = (self.ta(), self.hl_lines_ref.get_untracked(), self.preview_ref.get_untracked()) else {
            if tries < 30 {
                let me = self.clone();
                request_frame(move || me.init(tries + 1));
            }
            return;
        };
        if !ta.is_connected() && tries < 30 {
            let me = self.clone();
            request_frame(move || me.init(tries + 1));
            return;
        }
        self.inited.set(true);
        *self.hlr.borrow_mut() = Some(Highlighter::new(lines.unchecked_into()));

        // The coloured overlay must lay lines out exactly like the textarea. WebKit snaps
        // textarea lines to whole device pixels (at 0.9 zoom a 25.2px line is drawn 24.44px tall)
        // and wraps them by its own rules, which an ordinary element can't reproduce. So: no soft
        // wrap while highlighting (lines scroll sideways; character advances match exactly), the
        // line pitch is measured with a hidden probe textarea (`calibrate`), and `fit_height`
        // removes sub-pixel drift. "Wrap" switches to the plain, wrapping textarea without colours.
        {
            let me = Rc::downgrade(self);
            let cb = Closure::<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>::new(move |_, _| {
                if let Some(me) = me.upgrade() {
                    me.sync_geometry();
                }
            });
            if let Ok(ro) = web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()) {
                ro.observe(&ta);
                self.cleanup.borrow_mut().push(Box::new(move || {
                    ro.disconnect();
                    drop(cb);
                }));
            }
        }
        for ev in ["resize", "nd-theme"] {
            // A custom theme can change the mono font, and with it the line pitch.
            let me = Rc::downgrade(self);
            let h = window_event_listener_untyped(ev, move |_| {
                if let Some(me) = me.upgrade() {
                    me.sync_geometry();
                }
            });
            self.cleanup.borrow_mut().push(Box::new(move || h.remove()));
        }

        // SyncTeX inverse search
        {
            let (me, me2) = (self.clone(), self.clone());
            let off = wire_inverse_search(
                &preview,
                self.ctx.root,
                self.pdf.clone(),
                Rc::new(move || me.job.borrow().job.clone()),
                Rc::new(move |loc: SourceLoc| {
                    if loc.path == me2.st.borrow().path {
                        me2.goto_line(loc.line);
                    } else {
                        (me2.ctx.open_file)(loc.path, Some(loc.line));
                    }
                }),
            );
            self.cleanup.borrow_mut().push(off);
        }

        self.paint();
        self.set_wrap(storage_get("ndTexWrap").as_deref() == Some("1"));
        self.sync_geometry();
        {
            let me = self.clone();
            spawn_local(async move { me.compile(true).await });
        }
        let _ = ta.focus();
        self.register(&ta);
    }

    fn register(self: &Rc<Self>, ta: &HtmlTextAreaElement) {
        let finder = TextareaFinder::new(ta.clone());
        let f = finder.clone();
        let cbk = self.ctx.on_find_count.clone();
        let find: Rc<dyn Fn(String, bool, bool) -> LocalFuture<FindCount>> = Rc::new(move |q, fwd, again| {
            let c = f.find(&q, fwd, again);
            cbk(c);
            Box::pin(async move { c })
        });
        let cbk = self.ctx.on_find_count.clone();
        let clear: Rc<dyn Fn()> = Rc::new(move || {
            cbk(finder.clear());
        });
        let me = self.clone();
        let save: Rc<dyn Fn() -> LocalFuture<Result<bool, String>>> = Rc::new(move || {
            let me = me.clone();
            Box::pin(async move { me.save().await })
        });
        let me = self.clone();
        let goto: Rc<dyn Fn(u32)> = Rc::new(move |l| me.goto_line(l));
        let me = self.clone();
        let set_path: Rc<dyn Fn(String)> = Rc::new(move |p| me.st.borrow_mut().path = p);
        (self.ctx.register)(ViewerApi {
            can_edit: true,
            find: Some(find),
            clear_find: Some(clear),
            save: Some(save),
            set_path: Some(set_path),
            goto_line: Some(goto),
            jump_to_heading: None,
        });
    }

    fn destroy(&self) {
        self.destroyed.set(true);
        self.clear_timer();
        for f in self.cleanup.borrow_mut().drain(..) {
            f();
        }
        cancel_job(self.job.borrow().job.clone());
        self.pdf.destroy();
    }
}

/// Drag the gutter between source and preview (viewers.js `dragGutter`).
fn drag_gutter(ev: web_sys::PointerEvent, wrap: HtmlElement) {
    let Some(g) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
    let _ = g.set_pointer_capture(ev.pointer_id());
    let r = wrap.get_bounding_client_rect();
    let _ = wrap.class_list().add_1("dragging");
    let mv_slot: Rc<RefCell<Option<Closure<dyn FnMut(web_sys::PointerEvent)>>>> = Rc::new(RefCell::new(None));
    let w2 = wrap.clone();
    let mv = Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |e: web_sys::PointerEvent| {
        let pct = (((e.client_x() as f64 - r.left()) / r.width()) * 100.0).clamp(20.0, 80.0);
        let _ = w2.style().set_property("grid-template-columns", &format!("{pct}% 6px 1fr"));
    });
    let _ = g.add_event_listener_with_callback("pointermove", mv.as_ref().unchecked_ref());
    *mv_slot.borrow_mut() = Some(mv);
    let g2 = g.clone();
    let slot = mv_slot.clone();
    let up = Closure::once(move || {
        let _ = wrap.class_list().remove_1("dragging");
        if let Some(mv) = slot.borrow_mut().take() {
            let _ = g2.remove_event_listener_with_callback("pointermove", mv.as_ref().unchecked_ref());
        }
    });
    let opts = web_sys::AddEventListenerOptions::new();
    opts.set_once(true);
    let _ = g.add_event_listener_with_callback_and_add_event_listener_options("pointerup", up.as_ref().unchecked_ref(), &opts);
    up.forget();
}

/// Source editor with live PDF preview (latex.js `latexEditor`).
#[component]
pub fn LatexEditor(ctx: ViewerCtx) -> impl IntoView {
    let loaded: RwSignal<Option<Result<String, String>>> = RwSignal::new(None);
    {
        let ctx = ctx.clone();
        spawn_local(async move {
            let r = invoke::<_, String>("read_text", &json!({ "root": ctx.root, "path": ctx.path })).await;
            loaded.try_set(Some(r));
        });
    }
    let ctx_sv: StoredValue<ViewerCtx, LocalStorage> = StoredValue::new_local(ctx);
    move || match loaded.get() {
        None => view! { <div class="empty-state"><p class="muted">"Loading…"</p></div> }.into_any(),
        Some(Err(e)) => {
            let ctx = ctx_sv.get_value();
            (ctx.register)(ViewerApi::default());
            view! { <div class="empty-state"><h2>{base_name(&ctx.path).to_string()}</h2><p class="muted">{e}</p></div> }.into_any()
        }
        Some(Ok(text)) => view! { <LatexEditorBody ctx=ctx_sv.get_value() text=text/> }.into_any(),
    }
}

#[component]
fn LatexEditorBody(ctx: ViewerCtx, text: String) -> impl IntoView {
    let pdf = PdfHandle::new();
    pdf.set_on_find(ctx.on_find_count.clone());
    pdf.set_placeholder("Compiling…");
    let ed = Rc::new(Ed {
        pdf: pdf.clone(),
        job: Rc::new(RefCell::new(JobState { main: ctx.path.clone(), ..Default::default() })),
        st: RefCell::new(EdState { path: ctx.path.clone(), original: text.clone(), last: None, seq: 0, has_pdf: false, geom_key: String::new() }),
        ctx: ctx.clone(),
        wrap_ref: NodeRef::new(),
        area_ref: NodeRef::new(),
        hl_ref: NodeRef::new(),
        hl_lines_ref: NodeRef::new(),
        ta_ref: NodeRef::new(),
        probe_ref: NodeRef::new(),
        preview_ref: NodeRef::new(),
        hlr: RefCell::new(None),
        timer: RefCell::new(None),
        hl_queued: Cell::new(false),
        destroyed: Cell::new(false),
        inited: Cell::new(false),
        cleanup: RefCell::new(Vec::new()),
        chip: Chip::new(),
        problems: Problems::new(),
        export_disabled: RwSignal::new(true),
        wrap_on: RwSignal::new(false),
    });

    // Re-measure when the theme changes (custom themes can change the mono font).
    {
        let me = Rc::downgrade(&ed);
        let theme = ctx.theme;
        Effect::new(move |_| {
            let _ = theme.get();
            if let Some(me) = me.upgrade() {
                request_frame(move || me.sync_geometry());
            }
        });
    }
    {
        let me = ed.clone();
        request_frame(move || me.init(0));
    }
    let ed_c: StoredValue<Rc<Ed>, LocalStorage> = StoredValue::new_local(ed.clone());
    on_cleanup(move || ed_c.with_value(|e| e.destroy()));

    let on_pick: Rc<dyn Fn(Diag)> = {
        let ed = ed.clone();
        Rc::new(move |d: Diag| {
            let Some(line) = d.line else { return };
            let cur = ed.st.borrow().path.clone();
            match &d.path {
                Some(p) if *p != cur => (ed.ctx.open_file)(p.clone(), Some(line)),
                _ => ed.goto_line(line),
            }
        })
    };
    let extra: Rc<dyn Fn() -> AnyView> = {
        let ed = ed.clone();
        Rc::new(move || export_button(ed.ctx.root, ed.job.clone(), ed.export_disabled).into_any())
    };

    let tools = LATEX_TOOLS
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if t.sep {
                return view! { <span class="sep"></span> }.into_any();
            }
            let ed = ed.clone();
            let on_click = move |_| ed.apply_tool_idx(i);
            match (t.text, t.icon) {
                (Some(text), _) => view! { <button class="icon-btn tex-btn" title=t.title on:click=on_click>{text}</button> }.into_any(),
                (None, icon_name) => {
                    let svg = icon(icon_name.unwrap_or("file"), "");
                    view! { <button class="icon-btn" title=t.title inner_html=svg on:click=on_click></button> }.into_any()
                }
            }
        })
        .collect_view();

    let (e_in, e_key, e_click, e_scroll, e_comp, e_sync, e_wrap, e_drag) =
        (ed.clone(), ed.clone(), ed.clone(), ed.clone(), ed.clone(), ed.clone(), ed.clone(), ed.clone());
    let wrap_on = ed.wrap_on;
    let chip_view = ed.chip.view();

    view! {
        <div class="split tex-split" node_ref=ed.wrap_ref>
            <div class="split-edit">
                <div class="edit-tools">
                    {tools}
                    <span class="grow"></span>
                    <button
                        class="icon-btn tex-btn"
                        class:active=move || wrap_on.get()
                        title=move || {
                            if wrap_on.get() {
                                "Wrapping long lines (no colours). Click for coloured, unwrapped lines."
                            } else {
                                "Wrap long lines (shows plain text)"
                            }
                        }
                        on:click=move |_| {
                            let on = !e_wrap.is_wrapping();
                            e_wrap.set_wrap(on)
                        }
                    >"Wrap"</button>
                    {chip_view}
                    <button class="icon-btn" title="Show this line in the PDF (Ctrl+J)" inner_html=icon("arrowRight", "") on:click=move |_| e_sync.sync_to_pdf()></button>
                    <button
                        class="btn small primary"
                        title="Compile now (Ctrl+Enter)"
                        on:click=move |_| {
                            let me = e_comp.clone();
                            spawn_local(async move { me.compile(true).await });
                        }
                    >"Compile"</button>
                </div>
                <div class="tex-edit-area" class:wrap=move || wrap_on.get() node_ref=ed.area_ref>
                    <div class="tex-hl" aria-hidden="true" node_ref=ed.hl_ref>
                        <div class="tex-hl-lines" node_ref=ed.hl_lines_ref></div>
                    </div>
                    <textarea
                        class="editor tex-input"
                        spellcheck="false"
                        autocomplete="off"
                        autocapitalize="off"
                        node_ref=ed.ta_ref
                        prop:value=text
                        on:input=move |_| e_in.on_input()
                        on:keydown:capture=move |e| e_key.on_keydown(e)
                        on:click:capture=move |e: web_sys::MouseEvent| {
                            if e.ctrl_key() || e.meta_key() {
                                e_click.sync_to_pdf()
                            }
                        }
                        on:scroll=move |_| e_scroll.sync_scroll()
                    ></textarea>
                    <textarea class="editor tex-input tex-probe" tabindex="-1" aria-hidden="true" node_ref=ed.probe_ref></textarea>
                </div>
                <ProblemsPanel state=ed.problems on_pick=on_pick/>
            </div>
            <div
                class="split-gutter"
                on:pointerdown=move |e| {
                    if let Some(w) = e_drag.wrap_ref.get_untracked() {
                        drag_gutter(e, w.unchecked_into());
                    }
                }
            ></div>
            <div class="split-preview" node_ref=ed.preview_ref>
                <PdfSurface handle=pdf compact=true extra=extra/>
            </div>
        </div>
    }
}
