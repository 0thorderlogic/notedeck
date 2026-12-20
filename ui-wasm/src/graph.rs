//! Zero-dependency HTML5 `<canvas>` force-directed Graph View for linked files.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::rc::Rc;

use leptos::html;
use leptos::prelude::*;
use notedeck_types::GraphData;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::state::{use_store, Current};
use crate::tauri::get_graph_data;
use crate::util::spawn;

#[derive(Clone)]
struct SimNode {
    id: String,
    path: String,
    label: String,
    ext: String,
    tag_count: usize,
    degree: usize,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    radius: f64,
}

#[derive(Clone)]
struct SimEdge {
    a: usize,
    b: usize,
}

#[derive(Clone, Debug)]
struct Tooltip {
    x: f64,
    y: f64,
    label: String,
    path: String,
    degree: usize,
    tag_count: usize,
}

struct GraphState {
    all_nodes: Vec<SimNode>,
    all_edges: Vec<SimEdge>,
    nodes: Vec<SimNode>,
    edges: Vec<SimEdge>,
    local_mode: bool,
    focus_path: Option<String>,
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
    hovered: Option<usize>,
    dragging: bool,
    drag_moved: bool,
    last_mx: f64,
    last_my: f64,
    filter: String,
    alpha: f64,
    theme: String,
    width: f64,
    height: f64,
    destroyed: bool,
    raf_id: Option<i32>,
}

impl Default for GraphState {
    fn default() -> Self {
        Self {
            all_nodes: Vec::new(),
            all_edges: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
            local_mode: false,
            focus_path: None,
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            hovered: None,
            dragging: false,
            drag_moved: false,
            last_mx: 0.0,
            last_my: 0.0,
            filter: String::new(),
            alpha: 1.0,
            theme: "dark".into(),
            width: 800.0,
            height: 600.0,
            destroyed: false,
            raf_id: None,
        }
    }
}

fn rebuild_view(s: &mut GraphState) -> (usize, usize) {
    if !s.local_mode {
        s.nodes = s.all_nodes.clone();
        s.edges = s.all_edges.clone();
    } else if let Some(fp) = &s.focus_path {
        if let Some(start) = s.all_nodes.iter().position(|n| &n.path == fp) {
            let mut keep = HashSet::new();
            let mut frontier = vec![start];
            keep.insert(start);
            for _hop in 0..2 {
                let mut next = Vec::new();
                for u in frontier {
                    for e in &s.all_edges {
                        if e.a == u && keep.insert(e.b) {
                            next.push(e.b);
                        } else if e.b == u && keep.insert(e.a) {
                            next.push(e.a);
                        }
                    }
                }
                frontier = next;
            }
            let mut remap = HashMap::new();
            let mut nodes = Vec::new();
            for (old_i, n) in s.all_nodes.iter().enumerate() {
                if keep.contains(&old_i) {
                    let new_i = nodes.len();
                    remap.insert(old_i, new_i);
                    nodes.push(n.clone());
                }
            }
            let edges = s
                .all_edges
                .iter()
                .filter_map(|e| Some(SimEdge { a: *remap.get(&e.a)?, b: *remap.get(&e.b)? }))
                .collect();
            s.nodes = nodes;
            s.edges = edges;
        } else {
            s.nodes = Vec::new();
            s.edges = Vec::new();
        }
    } else {
        s.nodes = Vec::new();
        s.edges = Vec::new();
    }
    s.alpha = 1.0;
    s.pan_x = 0.0;
    s.pan_y = 0.0;
    s.zoom = 1.0;
    s.hovered = None;
    (s.nodes.len(), s.edges.len())
}

fn node_color(ext: &str, dark: bool) -> &'static str {
    match ext {
        "md" | "markdown" => if dark { "#60a5fa" } else { "#2563eb" },
        "pdf" => if dark { "#f87171" } else { "#dc2626" },
        "tex" | "latex" => if dark { "#4ade80" } else { "#16a34a" },
        "xlsx" | "xlsm" | "ods" | "csv" => if dark { "#fbbf24" } else { "#d97706" },
        "html" | "htm" => if dark { "#fb923c" } else { "#ea580c" },
        "docx" | "pptx" | "odt" | "odp" => if dark { "#818cf8" } else { "#4f46e5" },
        _ => if dark { "#94a3b8" } else { "#64748b" },
    }
}

fn build_sim(data: GraphData) -> (Vec<SimNode>, Vec<SimEdge>) {
    let n = data.nodes.len();
    let mut id_map = HashMap::with_capacity(n);
    let mut nodes = Vec::with_capacity(n);
    let spread = (n as f64).sqrt().max(2.0) * 55.0;
    for (i, gn) in data.nodes.into_iter().enumerate() {
        let angle = (i as f64) * 2.399_963_229_728_653; // golden angle
        let r = spread * ((i as f64 + 0.5) / (n.max(1) as f64)).sqrt();
        let radius = (4.5 + (gn.degree as f64).sqrt() * 2.2).clamp(4.5, 16.0);
        id_map.insert(gn.id.clone(), i);
        nodes.push(SimNode {
            id: gn.id,
            path: gn.path,
            label: gn.label,
            ext: gn.ext.to_ascii_lowercase(),
            tag_count: gn.tag_count,
            degree: gn.degree,
            x: r * angle.cos(),
            y: r * angle.sin(),
            vx: 0.0,
            vy: 0.0,
            radius,
        });
    }
    let mut edges = Vec::new();
    for e in data.edges {
        if let (Some(&a), Some(&b)) = (id_map.get(&e.source), id_map.get(&e.target)) {
            if a != b {
                edges.push(SimEdge { a, b });
            }
        }
    }
    (nodes, edges)
}

fn step_physics(st: &mut GraphState) {
    if st.alpha < 0.008 || st.nodes.is_empty() {
        return;
    }
    let n = st.nodes.len();
    let repulse = 3200.0;
    let spring_len = 95.0;
    let spring_k = 0.045;
    let gravity = 0.015;
    let damping = 0.82;

    // Pairwise repulsion (capped cheaply for large graphs).
    if n <= 350 {
        for i in 0..n {
            for j in (i + 1)..n {
                let dx = st.nodes[j].x - st.nodes[i].x;
                let dy = st.nodes[j].y - st.nodes[i].y;
                let d2 = dx * dx + dy * dy + 25.0;
                let f = repulse / d2;
                let d = d2.sqrt();
                let fx = f * dx / d;
                let fy = f * dy / d;
                st.nodes[i].vx -= fx * st.alpha;
                st.nodes[i].vy -= fy * st.alpha;
                st.nodes[j].vx += fx * st.alpha;
                st.nodes[j].vy += fy * st.alpha;
            }
        }
    } else {
        // Light local repulsion on very large graphs to stay responsive.
        for i in 0..n {
            let mut j = i + 1;
            let end = (i + 40).min(n);
            while j < end {
                let dx = st.nodes[j].x - st.nodes[i].x;
                let dy = st.nodes[j].y - st.nodes[i].y;
                let d2 = dx * dx + dy * dy + 25.0;
                let f = repulse / d2;
                let d = d2.sqrt();
                let fx = f * dx / d;
                let fy = f * dy / d;
                st.nodes[i].vx -= fx * st.alpha;
                st.nodes[i].vy -= fy * st.alpha;
                st.nodes[j].vx += fx * st.alpha;
                st.nodes[j].vy += fy * st.alpha;
                j += 1;
            }
        }
    }

    // Spring forces along edges.
    for e in &st.edges {
        let dx = st.nodes[e.b].x - st.nodes[e.a].x;
        let dy = st.nodes[e.b].y - st.nodes[e.a].y;
        let d = (dx * dx + dy * dy).sqrt().max(1.0);
        let disp = d - spring_len;
        let f = disp * spring_k * st.alpha;
        let fx = f * dx / d;
        let fy = f * dy / d;
        st.nodes[e.a].vx += fx;
        st.nodes[e.a].vy += fy;
        st.nodes[e.b].vx -= fx;
        st.nodes[e.b].vy -= fy;
    }

    // Center gravity & integration.
    for node in &mut st.nodes {
        node.vx = (node.vx - node.x * gravity * st.alpha) * damping;
        node.vy = (node.vy - node.y * gravity * st.alpha) * damping;
        node.x += node.vx;
        node.y += node.vy;
    }
    st.alpha *= 0.985;
}

fn matches_filter(node: &SimNode, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    node.label.to_ascii_lowercase().contains(filter)
        || node.path.to_ascii_lowercase().contains(filter)
        || node.ext.contains(filter)
}

fn draw(ctx: &CanvasRenderingContext2d, st: &GraphState) {
    let w = st.width;
    let h = st.height;
    let dark = st.theme != "light";

    ctx.clear_rect(0.0, 0.0, w, h);
    ctx.set_fill_style_str(if dark { "#141415" } else { "#ffffff" });
    ctx.fill_rect(0.0, 0.0, w, h);

    let _ = ctx.save();
    let _ = ctx.translate(w * 0.5 + st.pan_x, h * 0.5 + st.pan_y);
    let _ = ctx.scale(st.zoom, st.zoom);

    let filter = st.filter.trim();
    let mut neighbors = HashSet::new();
    if let Some(hov) = st.hovered {
        neighbors.insert(hov);
        for e in &st.edges {
            if e.a == hov {
                neighbors.insert(e.b);
            } else if e.b == hov {
                neighbors.insert(e.a);
            }
        }
    }

    // Draw edges.
    for e in &st.edges {
        let active = st.hovered.is_some_and(|h| e.a == h || e.b == h);
        let vis = matches_filter(&st.nodes[e.a], filter) && matches_filter(&st.nodes[e.b], filter);
        if active {
            ctx.set_stroke_style_str(if dark { "rgba(237,237,237,0.65)" } else { "rgba(23,23,23,0.6)" });
            ctx.set_line_width(1.6 / st.zoom);
        } else if !vis {
            ctx.set_stroke_style_str(if dark { "rgba(255,255,255,0.03)" } else { "rgba(0,0,0,0.03)" });
            ctx.set_line_width(0.8 / st.zoom);
        } else {
            ctx.set_stroke_style_str(if dark { "rgba(255,255,255,0.12)" } else { "rgba(0,0,0,0.12)" });
            ctx.set_line_width(1.0 / st.zoom);
        }
        ctx.begin_path();
        ctx.move_to(st.nodes[e.a].x, st.nodes[e.a].y);
        ctx.line_to(st.nodes[e.b].x, st.nodes[e.b].y);
        ctx.stroke();
    }

    // Draw nodes & labels.
    let font_size = (11.5 / st.zoom).clamp(8.0, 14.0);
    ctx.set_font(&format!("{font_size}px Inter, system-ui, sans-serif"));
    ctx.set_text_align("center");
    ctx.set_text_baseline("top");

    for (i, node) in st.nodes.iter().enumerate() {
        let is_hov = st.hovered == Some(i);
        let is_nbr = neighbors.contains(&i);
        let vis = matches_filter(node, filter);
        let dim = (!filter.is_empty() && !vis) || (st.hovered.is_some() && !is_nbr);

        ctx.set_global_alpha(if dim { 0.18 } else { 1.0 });
        ctx.begin_path();
        let _ = ctx.arc(node.x, node.y, if is_hov { node.radius + 2.0 } else { node.radius }, 0.0, 2.0 * PI);
        ctx.set_fill_style_str(node_color(&node.ext, dark));
        ctx.fill();

        if is_hov {
            ctx.set_stroke_style_str(if dark { "#ffffff" } else { "#171717" });
            ctx.set_line_width(2.0 / st.zoom);
            ctx.stroke();
        }

        if st.zoom > 0.55 || is_hov || is_nbr || node.degree >= 3 {
            ctx.set_fill_style_str(if dark { "#e5e5e5" } else { "#262626" });
            let _ = ctx.fill_text(&node.label, node.x, node.y + node.radius + 4.0);
        }
    }
    ctx.set_global_alpha(1.0);
    let _ = ctx.restore();
}

fn screen_to_world(st: &GraphState, sx: f64, sy: f64) -> (f64, f64) {
    (
        (sx - st.width * 0.5 - st.pan_x) / st.zoom,
        (sy - st.height * 0.5 - st.pan_y) / st.zoom,
    )
}

fn hit_test(st: &GraphState, sx: f64, sy: f64) -> Option<usize> {
    let (wx, wy) = screen_to_world(st, sx, sy);
    let mut best: Option<(usize, f64)> = None;
    for (i, n) in st.nodes.iter().enumerate() {
        let hit_r = n.radius + 5.0 / st.zoom;
        let dx = wx - n.x;
        let dy = wy - n.y;
        let d2 = dx * dx + dy * dy;
        if d2 <= hit_r * hit_r && best.is_none_or(|(_, bd)| d2 < bd) {
            best = Some((i, d2));
        }
    }
    best.map(|(i, _)| i)
}

fn resize_canvas(canvas: &HtmlCanvasElement, st: &mut GraphState) {
    let rect = canvas.get_bounding_client_rect();
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let dpr = web_sys::window().map_or(1.0, |win| win.device_pixel_ratio());
    canvas.set_width((w * dpr).round() as u32);
    canvas.set_height((h * dpr).round() as u32);
    st.width = w;
    st.height = h;
    if let Ok(Some(ctx)) = canvas.get_context("2d") {
        let ctx: CanvasRenderingContext2d = ctx.unchecked_into();
        let _ = ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
    }
}

#[component]
pub fn GraphView() -> impl IntoView {
    let store = use_store();
    let canvas_ref = NodeRef::<html::Canvas>::new();
    let wrap_ref = NodeRef::<html::Div>::new();
    let st = Rc::new(RefCell::new(GraphState::default()));
    let filter_sig = RwSignal::new(String::new());
    let local_mode = RwSignal::new(false);
    let tooltip: RwSignal<Option<Tooltip>> = RwSignal::new(None);
    let stats_text = RwSignal::new(String::from("Loading graph\u{2026}"));
    let empty_msg: RwSignal<Option<String>> = RwSignal::new(None);

    let initial_root = store.current.with_untracked(|c| match c {
        Some(Current::Entry { root, .. }) => Some(*root),
        _ => None,
    }).or_else(|| store.config.with_untracked(|c| c.roots.first().map(|r| r.id)));
    let root_sig = RwSignal::new(initial_root.unwrap_or(0));

    let load_seq = Rc::new(Cell::new(0u64));
    let load_graph = {
        let st = st.clone();
        let load_seq = load_seq.clone();
        Rc::new(move |root: u32| {
            if root == 0 {
                empty_msg.set(Some("Add a library folder to view the link graph.".into()));
                stats_text.set(String::new());
                return;
            }
            let seq = load_seq.get() + 1;
            load_seq.set(seq);
            let st = st.clone();
            let load_seq = load_seq.clone();
            empty_msg.set(None);
            stats_text.set("Loading\u{2026}".into());
            spawn(async move {
                match get_graph_data(root).await {
                    Ok(data) => {
                        if load_seq.get() != seq || st.borrow().destroyed {
                            return;
                        }
                        let nc = data.nodes.len();
                        let (nodes, edges) = build_sim(data);
                        let (shown_n, shown_e) = {
                            let mut s = st.borrow_mut();
                            s.all_nodes = nodes;
                            s.all_edges = edges;
                            s.focus_path = store.current.with_untracked(|c| match c {
                                Some(Current::Entry { path, is_dir: false, .. }) => Some(path.clone()),
                                _ => None,
                            });
                            rebuild_view(&mut s)
                        };
                        stats_text.set(format!("{shown_n} nodes \u{b7} {shown_e} links"));
                        empty_msg.set((nc == 0).then(|| "No linked files yet. Add [[wikilinks]] in Markdown notes to build the graph.".into()));
                    }
                    Err(e) => {
                        if load_seq.get() == seq {
                            stats_text.set("Error".into());
                            empty_msg.set(Some(format!("Could not load graph: {e}")));
                        }
                    }
                }
            });
        })
    };

    // Keep theme, filter, and local/global mode synced with the simulation state.
    {
        let st = st.clone();
        Effect::new(move |_| {
            let t = store.theme.get();
            st.borrow_mut().theme = t;
        });
    }
    {
        let st = st.clone();
        Effect::new(move |_| {
            let f = filter_sig.get().to_ascii_lowercase();
            st.borrow_mut().filter = f;
        });
    }
    {
        let st = st.clone();
        Effect::new(move |_| {
            let lm = local_mode.get();
            let fp = store.current.with(|c| match c {
                Some(Current::Entry { path, is_dir: false, .. }) => Some(path.clone()),
                _ => None,
            });
            let (shown_n, shown_e) = {
                let mut s = st.borrow_mut();
                s.local_mode = lm;
                s.focus_path = fp;
                if s.all_nodes.is_empty() {
                    return;
                }
                rebuild_view(&mut s)
            };
            stats_text.set(format!("{shown_n} nodes \u{b7} {shown_e} links"));
        });
    }

    // Reload whenever selected root changes.
    {
        let lg = load_graph.clone();
        Effect::new(move |_| {
            let r = root_sig.get();
            lg(r);
        });
    }

    // Handles released cleanly on unmount (prevents leaked ResizeObserver and rAF Rc cycle).
    let raf_slot: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::new(RefCell::new(None));
    let ro_slot: Rc<
        RefCell<Option<(web_sys::ResizeObserver, Closure<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>)>>,
    > = Rc::new(RefCell::new(None));

    // Start animation loop once canvas mounts.
    {
        let st = st.clone();
        let raf_slot = raf_slot.clone();
        let ro_slot = ro_slot.clone();
        canvas_ref.on_load(move |cv| {
            let canvas: HtmlCanvasElement = cv.unchecked_into();
            resize_canvas(&canvas, &mut st.borrow_mut());

            let raf_cb_inner = raf_slot.clone();
            let st_loop = st.clone();
            let cv_loop = canvas.clone();
            *raf_slot.borrow_mut() = Some(Closure::new(move || {
                let mut s = st_loop.borrow_mut();
                if s.destroyed {
                    return;
                }
                step_physics(&mut s);
                if let Ok(Some(ctx)) = cv_loop.get_context("2d") {
                    let ctx: CanvasRenderingContext2d = ctx.unchecked_into();
                    draw(&ctx, &s);
                }
                drop(s);
                if let Some(win) = web_sys::window() {
                    if let Some(cb) = raf_cb_inner.borrow().as_ref() {
                        if let Ok(id) = win.request_animation_frame(cb.as_ref().unchecked_ref()) {
                            st_loop.borrow_mut().raf_id = Some(id);
                        }
                    }
                }
            }));
            if let Some(win) = web_sys::window() {
                if let Some(cb) = raf_slot.borrow().as_ref() {
                    if let Ok(id) = win.request_animation_frame(cb.as_ref().unchecked_ref()) {
                        st.borrow_mut().raf_id = Some(id);
                    }
                }
            }
            // Resize canvas cleanly whenever viewport changes.
            let st_rz = st.clone();
            let cv_rz = canvas.clone();
            let ro_cb = Closure::<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>::new(move |_, _| {
                if !st_rz.borrow().destroyed {
                    resize_canvas(&cv_rz, &mut st_rz.borrow_mut());
                }
            });
            if let Ok(ro) = web_sys::ResizeObserver::new(ro_cb.as_ref().unchecked_ref()) {
                ro.observe(&canvas);
                *ro_slot.borrow_mut() = Some((ro, ro_cb));
            }
        });
    }

    // Cancel animation frame loop, break rAF cycle, and disconnect ResizeObserver on unmount.
    {
        let st = st.clone();
        let sv = StoredValue::new_local((st, raf_slot, ro_slot));
        on_cleanup(move || {
            sv.with_value(|(s, raf_slot, ro_slot)| {
                let mut st = s.borrow_mut();
                st.destroyed = true;
                if let Some(id) = st.raf_id.take() {
                    if let Some(win) = web_sys::window() {
                        let _ = win.cancel_animation_frame(id);
                    }
                }
                drop(st);
                let raf = raf_slot.borrow_mut().take();
                drop(raf);
                let ro_pair = ro_slot.borrow_mut().take();
                if let Some((ro, ro_cb)) = ro_pair {
                    ro.disconnect();
                    drop(ro_cb);
                }
            });
        });
    }

    let (st_pd, st_pm, st_pu, st_pl, st_wh, st_rs) =
        (st.clone(), st.clone(), st.clone(), st.clone(), st.clone(), st.clone());
    let roots = Memo::new(move |_| store.config.with(|c| c.roots.clone()));

    view! {
        <div class="graph-view" node_ref=wrap_ref>
            <div class="graph-toolbar">
                <strong class="graph-title">"Link Graph"</strong>
                <div class="graph-mode-toggle" role="tablist" aria-label="Graph scope">
                    <button class="graph-mode-btn" class:active=move || !local_mode.get()
                        on:click=move |_| local_mode.set(false)>"Global Graph"</button>
                    <button class="graph-mode-btn" class:active=move || local_mode.get()
                        on:click=move |_| local_mode.set(true)>"Local Graph"</button>
                </div>
                {move || {
                    let rs = roots.get();
                    (rs.len() > 1).then(|| view! {
                        <select class="graph-select"
                            prop:value=move || root_sig.get().to_string()
                            on:change=move |ev| {
                                if let Ok(id) = event_target_value(&ev).parse::<u32>() {
                                    root_sig.set(id);
                                }
                            }>
                            {rs.into_iter().map(|r| view! { <option value=r.id.to_string()>{r.name}</option> }).collect_view()}
                        </select>
                    })
                }}
                <input
                    class="graph-filter"
                    type="search"
                    placeholder="Filter by name, path, or ext\u{2026}"
                    prop:value=move || filter_sig.get()
                    on:input=move |ev| filter_sig.set(event_target_value(&ev))
                />
                <span class="graph-stats">{move || stats_text.get()}</span>
                <button class="btn small" on:click=move |_| {
                    let mut s = st_rs.borrow_mut();
                    s.pan_x = 0.0;
                    s.pan_y = 0.0;
                    s.zoom = 1.0;
                    s.alpha = 0.6;
                }>"Reset view"</button>
            </div>
            <div class="graph-stage">
                <canvas
                    class="graph-canvas"
                    node_ref=canvas_ref
                    on:pointerdown=move |ev: web_sys::PointerEvent| {
                        let Some(cv) = canvas_ref.get_untracked() else { return };
                        let _ = cv.set_pointer_capture(ev.pointer_id());
                        let mut s = st_pd.borrow_mut();
                        s.dragging = true;
                        s.drag_moved = false;
                        s.last_mx = ev.client_x() as f64;
                        s.last_my = ev.client_y() as f64;
                    }
                    on:pointermove=move |ev: web_sys::PointerEvent| {
                        let Some(cv) = canvas_ref.get_untracked() else { return };
                        let rect = cv.get_bounding_client_rect();
                        let sx = ev.client_x() as f64 - rect.left();
                        let sy = ev.client_y() as f64 - rect.top();
                        let mut s = st_pm.borrow_mut();
                        if s.dragging {
                            let dx = ev.client_x() as f64 - s.last_mx;
                            let dy = ev.client_y() as f64 - s.last_my;
                            if dx.abs() > 2.0 || dy.abs() > 2.0 {
                                s.drag_moved = true;
                            }
                            s.pan_x += dx;
                            s.pan_y += dy;
                            s.last_mx = ev.client_x() as f64;
                            s.last_my = ev.client_y() as f64;
                            tooltip.set(None);
                            return;
                        }
                        let hit = hit_test(&s, sx, sy);
                        s.hovered = hit;
                        tooltip.set(hit.map(|i| {
                            let n = &s.nodes[i];
                            Tooltip { x: sx + 14.0, y: sy + 14.0, label: n.label.clone(), path: n.path.clone(), degree: n.degree, tag_count: n.tag_count }
                        }));
                    }
                    on:pointerup=move |ev: web_sys::PointerEvent| {
                        let Some(cv) = canvas_ref.get_untracked() else { return };
                        let rect = cv.get_bounding_client_rect();
                        let sx = ev.client_x() as f64 - rect.left();
                        let sy = ev.client_y() as f64 - rect.top();
                        let open_path = {
                            let mut s = st_pu.borrow_mut();
                            let was_drag = s.drag_moved;
                            s.dragging = false;
                            if !was_drag {
                                hit_test(&s, sx, sy).map(|i| s.nodes[i].path.clone())
                            } else {
                                None
                            }
                        };
                        if let Some(path) = open_path {
                            let root = root_sig.get_untracked();
                            spawn(async move { store.open_entry(root, &path, None).await });
                        }
                    }
                    on:pointerleave=move |_| {
                        st_pl.borrow_mut().hovered = None;
                        tooltip.set(None);
                    }
                    on:wheel=move |ev: web_sys::WheelEvent| {
                        ev.prevent_default();
                        let Some(cv) = canvas_ref.get_untracked() else { return };
                        let rect = cv.get_bounding_client_rect();
                        let sx = ev.client_x() as f64 - rect.left();
                        let sy = ev.client_y() as f64 - rect.top();
                        let factor = if ev.delta_y() < 0.0 { 1.12 } else { 1.0 / 1.12 };
                        let mut s = st_wh.borrow_mut();
                        let old_zoom = s.zoom;
                        let new_zoom = (old_zoom * factor).clamp(0.25, 4.0);
                        let wx = (sx - s.width * 0.5 - s.pan_x) / old_zoom;
                        let wy = (sy - s.height * 0.5 - s.pan_y) / old_zoom;
                        s.zoom = new_zoom;
                        s.pan_x = sx - s.width * 0.5 - wx * new_zoom;
                        s.pan_y = sy - s.height * 0.5 - wy * new_zoom;
                    }
                ></canvas>
                {move || empty_msg.get().map(|m| view! { <div class="graph-empty">{m}</div> })}
                {move || tooltip.get().map(|t| view! {
                    <div class="graph-tooltip" style=format!("left: {}px; top: {}px;", t.x, t.y)>
                        <div class="graph-tt-title">{t.label}</div>
                        <div class="graph-tt-path">{t.path}</div>
                        <div class="graph-tt-meta">{format!("{} links \u{b7} {} tags", t.degree, t.tag_count)}</div>
                    </div>
                })}
                <div class="graph-legend" aria-label="File type legend">
                    {[
                        (".md", "#60a5fa", "#2563eb"),
                        (".pdf", "#f87171", "#dc2626"),
                        (".tex", "#4ade80", "#16a34a"),
                        (".xlsx", "#fbbf24", "#d97706"),
                        (".html", "#fb923c", "#ea580c"),
                    ]
                    .into_iter()
                    .map(|(lbl, dark_c, light_c)| {
                        let c = move || if store.theme.get() == "dark" { dark_c } else { light_c };
                        view! {
                            <span class="graph-legend-item">
                                <span class="graph-legend-dot" style=move || format!("background: {};", c())></span>
                                <span>{lbl}</span>
                            </span>
                        }
                    })
                    .collect_view()}
                </div>
            </div>
        </div>
    }
}
