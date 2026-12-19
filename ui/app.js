// NoteDeck UI controller: sidebar, tabs, history, toolbar, find, outline,
// companion notes drawer, search, organize actions.

import {
  invoke, listen, esc, h, icon, kindIcon, debounce, toast, modal, promptText, confirmBox,
  contextMenu, baseName, parentPath, fmtSize, fmtDate, setPreviewVars,
} from "./util.js";
import { openViewer, EDITABLE } from "./viewers.js";

const $ = (s, el = document) => el.querySelector(s);

// Surface UI errors on the app's stdout in debug builds (no-op in release).
const logErr = (msg) => invoke("debug_log", { msg }).catch(() => {});
window.addEventListener("error", (e) => logErr(`ERROR ${e.message} @ ${e.filename}:${e.lineno}`));
window.addEventListener("unhandledrejection", (e) => logErr(`REJECTION ${e.reason?.stack || e.reason}`));

const S = {
  config: null,
  hasLibreOffice: false,
  trees: new Map(), // root id -> nodes
  expanded: new Set(JSON.parse(localStorage.getItem("expanded") || "[]")),
  collapsedRoots: new Set(JSON.parse(localStorage.getItem("collapsedRoots") || "[]")),
  sidebarCollapsed: localStorage.getItem("sidebarCollapsed") === "1",
  current: null, // { root, path, kind, isDir, modified?, hasNote? } | { tag }
  view: null, // controller returned by the viewer
  edit: false,
  dirty: false,
  overview: { favorites: [], recent: [], tags: [] },
  justDragged: false,
  // Multi-tab bar
  tabs: [], // [{ root, path, kind, isDir }]
  // Back / forward history
  history: [], // [{ root, path, kind, isDir } | { tag }]
  histIdx: -1,
  navigatingHistory: false,
  // Keyboard tree focus
  kbFocus: null, // key(root, path)
  // Folder view sort & filter
  folderSort: { col: "name", dir: "asc" },
  folderFilter: "",
  // Companion notes drawer
  notesOpen: localStorage.getItem("notesOpen") === "1",
  notesPreview: false,
  notesTarget: null, // { root, path }
  notesBody: "",
  notesDirty: false,
  notesSaveTimer: null,
  notesSavedAt: "",
  notesWidth: Math.min(480, Math.max(280, +localStorage.getItem("notesWidth") || 340)),
  // Universal Find
  findOpen: false,
  findQuery: "",
  // TOC outline
  outlineOpen: false,
  outlineItems: [],
  // Autosave
  autosaveTimer: null,
  savingNow: false,
};

const KIND_LABEL = {
  folder: "Folder", html: "HTML", markdown: "Markdown", latex: "LaTeX", pdf: "PDF", docx: "Word",
  sheet: "Spreadsheet", pptx: "PowerPoint", office: "Document", image: "Image",
  text: "Text", other: "File",
};

const key = (root, path) => `${root}:${path}`;
const sameTarget = (a, b) => a && b && !a.tag && !b.tag && a.root === b.root && a.path === b.path;

// ================================================================== init

async function init() {
  // Probe debug_log (only registered in debug builds) before exposing window.__nd.
  const debugProbe = invoke("debug_log", { msg: "ui-ready" }).then(() => true).catch(() => false);
  const [cfg, hasLo, isDebug] = await Promise.all([
    invoke("get_config"),
    invoke("has_libreoffice").catch(() => false),
    debugProbe,
  ]);
  S.config = cfg;
  S.hasLibreOffice = !!hasLo;
  if (isDebug) {
    window.__nd = { S, openEntry, setEdit, save, openSearch, revealInTree, logErr, toggleNotes, openFind, applyTheme, applyViewerTheme };
  }

  applyTheme();
  document.documentElement.style.setProperty("--sidebar-w", S.config.sidebar_width + "px");
  document.documentElement.style.setProperty("--editor-font", S.config.font_size + "px");
  document.documentElement.style.setProperty("--notes-w", S.notesWidth + "px");
  document.body.classList.toggle("sidebar-collapsed", S.sidebarCollapsed);

  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
    if (S.config.theme === "system") {
      applyTheme();
      applyViewerTheme();
    }
  });

  bindChrome();
  initNotesDrawer();
  initFindBar();
  await refreshAll();

  listen("library-changed", (e) => onLibraryChanged(e.payload));
  listen("index-done", () => { if ($("#search-overlay").classList.contains("open")) runSearch(); });
  bindOsDrop();

  restoreTabs();

  const last = JSON.parse(localStorage.getItem("last") || "null");
  const node = last && findNode(last.root, last.path);
  if (node) {
    await openEntry(last.root, last.path, { kind: node.kind, isDir: node.is_dir });
  } else if (S.tabs.length) {
    const t = S.tabs[0];
    await openEntry(t.root, t.path, { kind: t.kind, isDir: t.isDir });
  } else {
    showHome();
  }
}

// CSS properties a custom theme set on <html>, so switching away can clear them.
let themeProps = [];

const customTheme = (value = S.config.theme) =>
  value?.startsWith("custom:") ? (S.config.custom_themes || []).find((t) => `custom:${t.id}` === value) : null;

function applyTheme() {
  const root = document.documentElement;
  for (const p of themeProps) root.style.removeProperty(p);
  themeProps = [];
  const custom = customTheme();
  const sys = matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  const t = S.config.theme;
  const pick = custom ? custom.base : t === "light" || t === "dark" ? t : sys;
  root.dataset.theme = pick === "dark" ? "dark" : "light";
  if (custom) {
    // Values were validated by the backend (theme.rs); setProperty can't escape the declaration.
    const set = (prop, value) => { root.style.setProperty(prop, value); themeProps.push(prop); };
    for (const [prop, value] of Object.entries(custom.colors || {})) {
      if (prop.startsWith("--") && CSS.supports("color", value)) set(prop, value);
    }
    if (custom.font_ui) set("--sans", `${custom.font_ui}, system-ui, sans-serif`);
    if (custom.font_mono) set("--mono", `${custom.font_mono}, ui-monospace, monospace`);
    if (custom.radius != null) set("--radius", `${custom.radius}px`);
    const cs = getComputedStyle(root);
    const v = (p) => cs.getPropertyValue(p).trim();
    setPreviewVars({ bg: v("--bg"), fg: v("--fg"), muted: v("--fg-muted"), border: v("--border"), code: v("--bg-sunken"), link: v("--fg") });
  } else {
    setPreviewVars(null);
  }
  window.dispatchEvent(new Event("nd-theme"));
}
const theme = () => document.documentElement.dataset.theme;

function applyViewerTheme() {
  const t = theme();
  if (S.view?.setTheme) {
    try { S.view.setTheme(t); } catch { /* ignore */ }
  } else if (!S.edit) {
    rerenderView();
  }
  if (S.notesOpen && S.notesPreview) renderNotesPreview();
}

async function refreshAll() {
  S.config = await invoke("get_config");
  await Promise.all(S.config.roots.map((r) => loadTree(r.id)));
  await loadOverview();
  renderTrees();
  renderTabs();
}

async function loadTree(root) {
  try { S.trees.set(root, await invoke("list_tree", { root })); }
  catch { S.trees.set(root, []); }
}

async function loadOverview() {
  try { S.overview = await invoke("overview"); } catch { /* ignore */ }
  renderOverview();
}

const reloadSoon = new Map();
function onLibraryChanged(root) {
  clearTimeout(reloadSoon.get(root));
  reloadSoon.set(root, setTimeout(async () => {
    await loadTree(root);
    renderTrees();
    loadOverview();
    const c = S.current;
    if (!c || c.tag || c.root !== root) return;
    const node = findNode(root, c.path);
    if (!node && c.path !== "") {
      if (!S.dirty) showMissing();
      return;
    }
    if (c.isDir) renderFolder();
    else if (!S.edit && !S.dirty && node && node.modified !== c.modified) {
      c.modified = node.modified;
      rerenderView(); // changed outside the app
    }
  }, 350));
}

// ================================================================== tabs & history

function restoreTabs() {
  let raw = [];
  if (Array.isArray(S.config?.open_tabs) && S.config.open_tabs.length) {
    raw = S.config.open_tabs;
  } else {
    try { raw = JSON.parse(localStorage.getItem("openTabs") || "[]"); } catch { raw = []; }
  }
  const seen = new Set();
  const valid = [];
  for (const t of raw) {
    const root = Number(t.root);
    const path = String(t.path ?? "");
    if (!Number.isFinite(root) || seen.has(key(root, path))) continue;
    const node = findNode(root, path);
    if (!node) continue;
    seen.add(key(root, path));
    valid.push({ root, path, kind: node.kind, isDir: node.is_dir });
  }
  S.tabs = valid;
  renderTabs();
}

const persistTabs = debounce(() => {
  localStorage.setItem("openTabs", JSON.stringify(S.tabs));
  invoke("set_settings", {
    openTabs: S.tabs.map((t) => ({ root: t.root, path: t.path })),
  }).catch(() => {
    // Fallback ignored if Config.open_tabs has a different schema.
  });
}, 250);

function ensureTab(root, path, kind, isDir) {
  const existing = S.tabs.find((t) => t.root === root && t.path === path);
  if (existing) {
    existing.kind = kind;
    existing.isDir = isDir;
  } else {
    S.tabs.push({ root, path, kind, isDir });
  }
  persistTabs();
  renderTabs();
}

function renderTabs() {
  const bar = $("#tab-bar");
  if (!bar) return;
  if (!S.tabs.length) {
    bar.innerHTML = "";
    return;
  }
  bar.innerHTML = S.tabs
    .map((t, i) => {
      const active = S.current && !S.current.tag && S.current.root === t.root && S.current.path === t.path;
      const isDirty = active && S.dirty;
      const label = t.path === "" ? rootName(t.root) : baseName(t.path);
      return `<div class="tab ${active ? "active" : ""} ${isDirty ? "dirty" : ""}" role="tab" aria-selected="${active}" data-i="${i}" title="${esc(rootName(t.root) + (t.path ? " / " + t.path : ""))}">
        ${kindIcon(t.kind || "file")}
        <span class="tab-title">${esc(label)}</span>
        <span class="tab-dirty" aria-label="Unsaved changes"></span>
        <button class="tab-close" data-close="${i}" title="Close tab (Ctrl+W)">${icon("x")}</button>
      </div>`;
    })
    .join("");
  bar.querySelector(".tab.active")?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

async function closeTab(idx) {
  const t = S.tabs[idx];
  if (!t) return;
  const isActive = S.current && !S.current.tag && S.current.root === t.root && S.current.path === t.path;
  if (isActive && !(await confirmLeave())) return;
  S.tabs.splice(idx, 1);
  persistTabs();
  if (!isActive) {
    renderTabs();
    return;
  }
  if (!S.tabs.length) {
    showHome();
    renderTabs();
    return;
  }
  const next = S.tabs[Math.min(idx, S.tabs.length - 1)];
  revealInTree(next.root, next.path);
  await openEntry(next.root, next.path, { kind: next.kind, isDir: next.isDir });
}

function cycleTab(dir) {
  if (S.tabs.length < 2) return;
  const curIdx = S.tabs.findIndex((t) => S.current && !S.current.tag && t.root === S.current.root && t.path === S.current.path);
  const nextIdx = (Math.max(curIdx, 0) + dir + S.tabs.length) % S.tabs.length;
  const t = S.tabs[nextIdx];
  revealInTree(t.root, t.path);
  openEntry(t.root, t.path, { kind: t.kind, isDir: t.isDir });
}

function bindTabBar() {
  const bar = $("#tab-bar");
  if (!bar) return;
  bar.addEventListener("click", (e) => {
    const closeBtn = e.target.closest("[data-close]");
    if (closeBtn) {
      e.stopPropagation();
      closeTab(+closeBtn.dataset.close);
      return;
    }
    const tab = e.target.closest(".tab");
    if (!tab) return;
    const t = S.tabs[+tab.dataset.i];
    if (!t) return;
    revealInTree(t.root, t.path);
    openEntry(t.root, t.path, { kind: t.kind, isDir: t.isDir });
  });
  bar.addEventListener("auxclick", (e) => {
    if (e.button !== 1) return;
    const tab = e.target.closest(".tab");
    if (!tab) return;
    e.preventDefault();
    closeTab(+tab.dataset.i);
  });
}

function pushHistory(entry) {
  if (S.navigatingHistory) return;
  const cur = S.history[S.histIdx];
  const eq = cur && (entry.tag ? cur.tag === entry.tag : sameTarget(cur, entry));
  if (eq) return;
  S.history = S.history.slice(0, S.histIdx + 1);
  S.history.push(entry.tag ? { tag: entry.tag } : { root: entry.root, path: entry.path, kind: entry.kind, isDir: entry.isDir });
  if (S.history.length > 100) S.history.shift();
  S.histIdx = S.history.length - 1;
}

async function navHistory(delta) {
  const nextIdx = S.histIdx + delta;
  if (nextIdx < 0 || nextIdx >= S.history.length) return;
  const target = S.history[nextIdx];
  S.navigatingHistory = true;
  try {
    S.histIdx = nextIdx;
    if (target.tag) await openTag(target.tag);
    else {
      revealInTree(target.root, target.path);
      await openEntry(target.root, target.path, { kind: target.kind, isDir: target.isDir });
    }
  } finally {
    S.navigatingHistory = false;
  }
}

function buildNavGroup() {
  const canBack = S.histIdx > 0;
  const canFwd = S.histIdx < S.history.length - 1;
  const el = h(`<div class="nav-group">
    <button class="icon-btn" id="tb-sidebar-toggle" title="Toggle sidebar (Ctrl+\\)" ${S.sidebarCollapsed ? "" : "hidden"}>${icon("panelLeft")}</button>
    <button class="icon-btn" id="tb-back" title="Back (Alt+Left)" ${canBack ? "" : "disabled"}>${icon("arrowLeft")}</button>
    <button class="icon-btn" id="tb-fwd" title="Forward (Alt+Right)" ${canFwd ? "" : "disabled"}>${icon("arrowRight")}</button>
  </div>`);
  $("#tb-sidebar-toggle", el).onclick = toggleSidebar;
  $("#tb-back", el).onclick = () => navHistory(-1);
  $("#tb-fwd", el).onclick = () => navHistory(1);
  return el;
}

// ================================================================== sidebar & tree

function toggleSidebar() {
  S.sidebarCollapsed = !S.sidebarCollapsed;
  document.body.classList.toggle("sidebar-collapsed", S.sidebarCollapsed);
  localStorage.setItem("sidebarCollapsed", S.sidebarCollapsed ? "1" : "0");
  const btn = $("#tb-sidebar-toggle");
  if (btn) btn.hidden = !S.sidebarCollapsed;
}

function rootName(id) {
  return S.config.roots.find((r) => r.id === id)?.name ?? "Library";
}

function findNode(root, path) {
  if (path === "") return { name: rootName(root), path: "", is_dir: true, kind: "folder", children: S.trees.get(root) || [] };
  let nodes = S.trees.get(root);
  if (!nodes) return null;
  const parts = path.split("/");
  let node = null;
  for (let i = 0; i < parts.length; i++) {
    const want = parts.slice(0, i + 1).join("/");
    node = nodes.find((n) => n.path === want);
    if (!node) return null;
    nodes = node.children || [];
  }
  return node;
}

function countFiles(nodes) {
  let n = 0;
  for (const x of nodes || []) n += x.is_dir ? countFiles(x.children) : 1;
  return n;
}

function saveExpanded() {
  localStorage.setItem("expanded", JSON.stringify([...S.expanded]));
  localStorage.setItem("collapsedRoots", JSON.stringify([...S.collapsedRoots]));
}

// Sidebar tree. `renderTrees` is the one full rebuild (use it when the tree's
// structure changed); `setFolderOpen`/`syncOpenState` and `setActiveRow` are the
// targeted updates for folder expand/collapse and active/keyboard-focus changes.
// `rowIndex` maps key(root, path) -> row element for the current DOM, so rows are
// never looked up with selectors built from raw paths. Handlers are delegated on
// #trees (see bindTree), so inserted rows need no wiring.
const rowIndex = new Map();
let activeRowEl = null;

const currentKey = () => (S.current && !S.current.tag ? key(S.current.root, S.current.path) : "");

function treeRowsHtml(root, nodes, depth, cur, kb) {
  return nodes
    .map((n) => {
      const k = key(root, n.path);
      const open = n.is_dir && S.expanded.has(k);
      return `<li>
          <div class="row ${k === cur ? "active" : ""} ${k === kb ? "kb-focus" : ""}" data-root="${root}" data-path="${esc(n.path)}" data-dir="${n.is_dir ? 1 : 0}" data-kind="${n.kind}" style="--depth:${depth}" title="${esc(n.name)}">
            <span class="twisty ${n.is_dir ? (open ? "open" : "") : "none"}">${n.is_dir ? icon("chevron") : ""}</span>
            ${kindIcon(n.kind, open)}<span class="label">${esc(n.name)}</span>
          </div>
          ${open && n.children?.length ? `<ul>${treeRowsHtml(root, n.children, depth + 1, cur, kb)}</ul>` : ""}
        </li>`;
    })
    .join("");
}

function indexRows(container) {
  for (const r of container.querySelectorAll(".row")) rowIndex.set(key(+r.dataset.root, r.dataset.path), r);
}

function unindexRows(container) {
  for (const r of container.querySelectorAll(".row")) {
    const k = key(+r.dataset.root, r.dataset.path);
    if (rowIndex.get(k) === r) rowIndex.delete(k);
  }
  if (activeRowEl && container.contains(activeRowEl)) activeRowEl = null;
}

function renderTrees() {
  const el = $("#trees");
  const scroller = $("#side-scroll");
  const top = scroller ? scroller.scrollTop : 0;
  rowIndex.clear();
  activeRowEl = null;
  if (!S.config.roots.length) {
    el.innerHTML = `<div class="side-empty">No library yet.<br><button class="btn small primary" id="side-add-root">${icon("plus")} Add a folder</button></div>`;
    $("#side-add-root").onclick = addRoot;
    return;
  }
  const cur = currentKey();
  const kb = S.kbFocus || "";
  el.innerHTML = S.config.roots
    .map((r) => {
      const nodes = S.trees.get(r.id) || [];
      const open = !S.collapsedRoots.has(r.id);
      const rk = key(r.id, "");
      return `<div class="tree-root">
        <div class="row root-row ${rk === cur ? "active" : ""} ${rk === kb ? "kb-focus" : ""}" data-root="${r.id}" data-path="" data-dir="1" data-kind="folder" title="${esc(r.path)}">
          <span class="twisty ${open ? "open" : ""}">${icon("chevron")}</span>${icon("library")}<span class="label">${esc(r.name)}</span><span class="count">${countFiles(nodes)}</span>
        </div>
        ${open ? `<ul>${treeRowsHtml(r.id, nodes, 1, cur, kb)}</ul>` : ""}
      </div>`;
    })
    .join("");
  indexRows(el);
  activeRowEl = rowIndex.get(cur) || null;
  if (scroller) scroller.scrollTop = top;
}

// Make one folder row's open/closed look match S.expanded / S.collapsedRoots,
// touching only that folder's own node: twisty + icon classes and its child
// list (rendered or removed). Returns false if the row can't be handled
// incrementally, so the caller can fall back to a full rebuild.
function setFolderOpen(root, path) {
  const row = rowIndex.get(key(root, path));
  if (!row || !row.isConnected) return false;
  const isRoot = path === "";
  const open = isRoot ? !S.collapsedRoots.has(root) : S.expanded.has(key(root, path));
  const tw = row.firstElementChild;
  if (!tw || tw.classList.contains("open") === open) return true; // already in sync
  tw.classList.toggle("open", open);
  let ul = row.nextElementSibling?.tagName === "UL" ? row.nextElementSibling : null;
  if (!isRoot) {
    const old = tw.nextElementSibling;
    if (old?.classList.contains("ic")) old.replaceWith(h(kindIcon(row.dataset.kind, open)));
  }
  if (!open) {
    if (ul) { unindexRows(ul); ul.remove(); }
    return true;
  }
  if (ul) return true;
  const node = isRoot ? null : findNode(root, path);
  if (!isRoot && !node) return false;
  const nodes = isRoot ? S.trees.get(root) || [] : node.children;
  if (!nodes?.length) return true;
  const depth = (parseInt(row.style.getPropertyValue("--depth"), 10) || 0) + 1;
  row.insertAdjacentHTML("afterend", `<ul>${treeRowsHtml(root, nodes, depth, currentKey(), S.kbFocus || "")}</ul>`);
  indexRows(row.nextElementSibling);
  return true;
}

// Bring every folder's open state in line with S (after revealInTree / expanding
// a folder by selecting it). Only folders that differ are touched.
function syncOpenState() {
  for (const row of [...$("#trees").querySelectorAll('.row[data-dir="1"]')]) {
    if (!row.isConnected) continue; // removed along with a collapsed ancestor
    if (!setFolderOpen(+row.dataset.root, row.dataset.path)) return renderTrees();
  }
}

// Move the active / keyboard-focus classes to the rows for S.current / S.kbFocus.
function setActiveRow() {
  const el = $("#trees");
  const cur = currentKey();
  const kb = S.kbFocus || "";
  const next = cur ? rowIndex.get(cur) || null : null;
  if (activeRowEl && activeRowEl !== next) activeRowEl.classList.remove("active");
  next?.classList.add("active");
  activeRowEl = next;
  const kbRow = kb ? rowIndex.get(kb) || null : null;
  for (const r of el.querySelectorAll(".row.kb-focus")) if (r !== kbRow) r.classList.remove("kb-focus");
  kbRow?.classList.add("kb-focus");
}

function revealInTree(root, path) {
  S.collapsedRoots.delete(root);
  if (path) {
    const parts = path.split("/");
    for (let i = 1; i < parts.length; i++) S.expanded.add(key(root, parts.slice(0, i).join("/")));
  }
  saveExpanded();
}

function toggleFolder(root, path) {
  if (path === "") {
    S.collapsedRoots.has(root) ? S.collapsedRoots.delete(root) : S.collapsedRoots.add(root);
  } else {
    const k = key(root, path);
    S.expanded.has(k) ? S.expanded.delete(k) : S.expanded.add(k);
  }
  saveExpanded();
  if (!setFolderOpen(root, path)) renderTrees();
  else setActiveRow(); // keyboard-focus ring follows S.kbFocus
}

function rowTarget(row) {
  return { root: +row.dataset.root, path: row.dataset.path, isDir: row.dataset.dir === "1", kind: row.dataset.kind };
}

function bindTree() {
  const el = $("#trees");
  el.setAttribute("tabindex", "0");
  el.addEventListener("click", (e) => {
    if (S.justDragged) return;
    const row = e.target.closest(".row");
    if (!row) return;
    const t = rowTarget(row);
    S.kbFocus = key(t.root, t.path);
    if (t.isDir && e.target.closest(".twisty")) return toggleFolder(t.root, t.path);
    if (t.isDir) {
      const k = key(t.root, t.path);
      const isCurrent = S.current && !S.current.tag && key(S.current.root, S.current.path) === k;
      if (isCurrent || t.path === "") toggleFolder(t.root, t.path);
      else if (!S.expanded.has(k)) { S.expanded.add(k); saveExpanded(); }
    }
    openEntry(t.root, t.path, t);
  });
  el.addEventListener("contextmenu", (e) => {
    const row = e.target.closest(".row");
    if (!row) return;
    e.preventDefault();
    entryMenu(e.clientX, e.clientY, rowTarget(row));
  });
  el.addEventListener("keydown", (e) => {
    if (!["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight", "Enter"].includes(e.key)) return;
    const rows = [...el.querySelectorAll(".row")];
    if (!rows.length) return;
    let idx = rows.findIndex((r) => key(+r.dataset.root, r.dataset.path) === S.kbFocus);
    if (idx < 0) idx = rows.findIndex((r) => r.classList.contains("active"));
    if (idx < 0) idx = 0;
    const setFocus = (row) => {
      if (!row) return;
      el.querySelectorAll(".kb-focus").forEach((x) => x.classList.remove("kb-focus"));
      row.classList.add("kb-focus");
      S.kbFocus = key(+row.dataset.root, row.dataset.path);
      row.scrollIntoView({ block: "nearest" });
    };
    const row = rows[idx];
    const t = rowTarget(row);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setFocus(rows[Math.min(rows.length - 1, idx + 1)]);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setFocus(rows[Math.max(0, idx - 1)]);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      if (!t.isDir) return;
      const isOpen = t.path === "" ? !S.collapsedRoots.has(t.root) : S.expanded.has(key(t.root, t.path));
      if (!isOpen) toggleFolder(t.root, t.path);
      else if (rows[idx + 1]) setFocus(rows[idx + 1]);
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      const isOpen = t.isDir && (t.path === "" ? !S.collapsedRoots.has(t.root) : S.expanded.has(key(t.root, t.path)));
      if (isOpen) {
        toggleFolder(t.root, t.path);
      } else if (t.path !== "") {
        const pp = parentPath(t.path);
        const parentRow = rows.find((r) => +r.dataset.root === t.root && r.dataset.path === pp);
        setFocus(parentRow);
      }
    } else if (e.key === "Enter") {
      e.preventDefault();
      openEntry(t.root, t.path, t);
    }
  });
  enableDragMove(el);
}

// ================================================================== drag to move (same-library & cross-library)

function enableDragMove(container) {
  container.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const row = e.target.closest("[data-path]");
    if (!row || row.dataset.path === "") return;
    const src = rowTarget(row);
    const start = { x: e.clientX, y: e.clientY };
    let ghost = null, target = null;
    const move = (ev) => {
      if (!ghost) {
        if (Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 6) return;
        ghost = h(`<div class="drag-ghost">${kindIcon(src.kind)}<span>${esc(baseName(src.path))}</span></div>`);
        document.body.append(ghost);
        document.body.classList.add("is-dragging");
      }
      ghost.style.transform = `translate(${ev.clientX + 14}px, ${ev.clientY + 10}px)`;
      const el = document.elementFromPoint(ev.clientX, ev.clientY)?.closest('[data-dir="1"]');
      const sameRoot = el && +el.dataset.root === src.root;
      const ok = el && (!sameRoot || (el.dataset.path !== src.path && !el.dataset.path.startsWith(src.path + "/") && el.dataset.path !== parentPath(src.path)));
      const next = ok ? el : null;
      if (next !== target) { target?.classList.remove("drop-target"); target = next; target?.classList.add("drop-target"); }
    };
    const up = async () => {
      window.removeEventListener("pointermove", move);
      if (!ghost) return;
      ghost.remove();
      document.body.classList.remove("is-dragging");
      S.justDragged = true;
      setTimeout(() => (S.justDragged = false), 50);
      if (target) {
        target.classList.remove("drop-target");
        const destRoot = +target.dataset.root;
        const destDir = target.dataset.path;
        if (destRoot === src.root) await moveEntry(src.root, src.path, destDir);
        else await moveEntryCrossRoot(src.root, src.path, destRoot, destDir);
      }
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up, { once: true });
  });
}

// ================================================================== OS drag & drop → import

function bindOsDrop() {
  const wv = window.__TAURI__.webview?.getCurrentWebview?.();
  if (!wv) return;
  const overlay = $("#drop-overlay");
  wv.onDragDropEvent(async (ev) => {
    const p = ev.payload;
    if (p.type === "enter" || p.type === "over") {
      if (p.type === "enter") {
        const d = dropTarget();
        overlay.querySelector("b").textContent = d ? `${rootName(d.root)}${d.path ? " / " + d.path : ""}` : "a new library";
      }
      overlay.classList.add("show");
    } else if (p.type === "leave") overlay.classList.remove("show");
    else if (p.type === "drop") {
      overlay.classList.remove("show");
      const d = dropTarget();
      if (!d) {
        if (p.paths.length === 1) {
          try {
            const r = await invoke("add_root", { path: p.paths[0] });
            await refreshAll();
            openEntry(r.id, "", { isDir: true, kind: "folder" });
          } catch (e) { toast(String(e), "error"); }
        }
        return;
      }
      importPaths(d.root, d.path, p.paths);
    }
  });
}

function dropTarget() {
  const c = S.current;
  if (c && !c.tag) return { root: c.root, path: c.isDir ? c.path : parentPath(c.path) };
  const r = S.config.roots[0];
  return r ? { root: r.id, path: "" } : null;
}

async function importPaths(root, dir, paths) {
  try {
    const added = await invoke("import_files", { root, destDir: dir, files: paths, mode: "copy" });
    await loadTree(root);
    revealInTree(root, dir ? dir + "/x" : "");
    renderTrees();
    if (S.current?.isDir && S.current.root === root && S.current.path === dir) renderFolder();
    toast(`Imported ${added.length} item${added.length === 1 ? "" : "s"} into ${dir || rootName(root)}`);
  } catch (e) { toast(String(e), "error"); }
}

// ================================================================== sidebar overview

function renderOverview() {
  const { favorites, recent, tags } = S.overview;
  const item = (e) => `<li><div class="row flat" data-root="${e.root}" data-path="${esc(e.path)}" data-dir="${e.kind === "folder" ? 1 : 0}" data-kind="${e.kind}" title="${esc(rootName(e.root) + " / " + e.path)}">${kindIcon(e.kind)}<span class="label">${esc(e.name)}</span></div></li>`;
  const fav = $("#sec-fav"), rec = $("#sec-recent"), tg = $("#sec-tags");
  fav.hidden = !favorites.length;
  rec.hidden = !recent.length;
  tg.hidden = !tags.length;
  $("ul", fav).innerHTML = favorites.map(item).join("");
  $("ul", rec).innerHTML = recent.slice(0, 8).map(item).join("");
  $(".tag-cloud", tg).innerHTML = tags.map(([t, n]) => `<button class="tag ${S.current?.tag === t ? "active" : ""}" data-tag="${esc(t)}">#${esc(t)} <small>${n}</small></button>`).join("");
  $("#tag-options").innerHTML = tags.map(([t]) => `<option value="${esc(t)}">`).join("");
}

function bindOverview() {
  for (const id of ["#sec-fav", "#sec-recent"]) {
    $(id).addEventListener("click", (e) => {
      const row = e.target.closest(".row");
      if (row) { const t = rowTarget(row); revealInTree(t.root, t.path); openEntry(t.root, t.path, t); }
    });
    $(id).addEventListener("contextmenu", (e) => {
      const row = e.target.closest(".row");
      if (row) { e.preventDefault(); entryMenu(e.clientX, e.clientY, rowTarget(row)); }
    });
  }
  $("#sec-tags").addEventListener("click", (e) => {
    const b = e.target.closest("[data-tag]");
    if (b) openTag(b.dataset.tag);
  });
  document.querySelectorAll(".side-section > h3[data-collapse]").forEach((h3) =>
    h3.addEventListener("click", (e) => { if (!e.target.closest("button")) h3.parentElement.classList.toggle("collapsed"); }));
}

// ================================================================== opening & switching files

async function confirmLeave() {
  if (!S.dirty) return true;
  if (S.config?.autosave !== false && S.view?.save) {
    clearTimeout(S.autosaveTimer);
    const ok = await save({ silent: true });
    if (ok) return true;
  }
  const r = await modal({
    title: "Unsaved changes",
    message: `Save changes to <b>${esc(baseName(S.current.path))}</b>?`,
    buttons: [{ label: "Cancel", value: null }, { label: "Discard", value: "discard", danger: true }, { label: "Save", value: "save", primary: true }],
  });
  if (!r) return false;
  if (r.button === "save") { const ok = await save(); if (!ok) return false; }
  S.dirty = false;
  return true;
}

function destroyView() {
  clearTimeout(S.autosaveTimer);
  try { S.view?.destroy?.(); } catch { /* ignore */ }
  S.view = null;
  S.outlineItems = [];
  closeFind({ silent: true });
  closeOutline();
  updateWordStats(null);
}

async function openEntry(root, path, { isDir, edit } = {}) {
  if (!(await confirmLeave())) return;
  await flushNotesSave();
  const node = findNode(root, path);
  if (!node) return showHome();
  destroyView();

  const wantsEdit = typeof edit === "boolean"
    ? edit
    : (!node.is_dir && EDITABLE.has(node.kind) && S.config?.default_editor_mode === "edit");

  S.current = { root, path, kind: node.kind, isDir: node.is_dir, modified: node.modified, hasNote: false };
  S.edit = wantsEdit && EDITABLE.has(node.kind);
  setDirty(false);
  localStorage.setItem("last", JSON.stringify({ root, path }));
  ensureTab(root, path, node.kind, node.is_dir);
  pushHistory(S.current);
  syncOpenState(); // ancestors revealed by the caller / folder just selected
  setActiveRow();
  renderOverview();

  if (node.is_dir) {
    S.folderFilter = "";
    renderFolder();
    syncNotesDrawer();
    return;
  }
  await renderFile();
  syncNotesDrawer();
  invoke("touch_recent", { root, path }).then(loadOverview).catch(() => {});
}

function setDirty(d) {
  S.dirty = d;
  document.body.classList.toggle("dirty", d);
  const b = $("#tb-save");
  if (b) b.disabled = !d;
  document.title = (d ? "● " : "") + (S.current?.path ? baseName(S.current.path) + " — " : "") + "NoteDeck";
  renderTabs();
  if (d && S.config?.autosave !== false && S.view?.save) {
    clearTimeout(S.autosaveTimer);
    S.autosaveTimer = setTimeout(() => {
      if (S.dirty && !S.savingNow) save({ silent: true });
    }, 1500);
  }
}

function updateWordStats(stats) {
  const el = $("#status-words");
  if (!el) return;
  if (!stats || typeof stats.words !== "number") {
    el.textContent = "";
    return;
  }
  const mins = stats.reading_mins ?? Math.max(1, Math.ceil(stats.words / 200));
  el.textContent = `${stats.words.toLocaleString()} word${stats.words === 1 ? "" : "s"} · ${mins} min read`;
}

function breadcrumb(root, path) {
  const parts = path ? path.split("/") : [];
  let acc = "";
  const crumbs = [`<button class="crumb" data-path="">${icon("library")}${esc(rootName(root))}</button>`];
  parts.forEach((p, i) => {
    acc = acc ? acc + "/" + p : p;
    const last = i === parts.length - 1;
    crumbs.push(`<span class="crumb-sep">/</span>${last ? `<span class="crumb current">${esc(p)}</span>` : `<button class="crumb" data-path="${esc(acc)}">${esc(p)}</button>`}`);
  });
  const el = h(`<nav class="breadcrumb">${crumbs.join("")}</nav>`);
  el.querySelectorAll("button.crumb").forEach((b) => (b.onclick = () => openEntry(root, b.dataset.path, { isDir: true })));
  return el;
}

function setToolbar(...children) {
  $("#toolbar").replaceChildren(...children.filter(Boolean));
}

function setStatus(text) {
  $("#statusbar .status-text").textContent = text || "";
}

// ------------------------------------------------------------------ file view

async function renderFile() {
  const c = S.current;
  const node = findNode(c.root, c.path);
  const meta = await invoke("get_meta", { root: c.root, path: c.path }).catch(() => ({ tags: [], favorite: false, has_note: false }));
  if (S.current !== c) return;
  c.hasNote = !!meta.has_note;
  const editable = EDITABLE.has(c.kind);
  const isMd = c.kind === "markdown";
  const hasOutline = isMd || c.kind === "docx";

  const actions = h(`<div class="tb-actions">
    <div class="tags-edit">${meta.tags.map((t) => `<span class="tag chip">#${esc(t)}<button data-rm="${esc(t)}" title="Remove tag">${icon("x")}</button></span>`).join("")}
      <input class="tag-input" list="tag-options" placeholder="Add tag" spellcheck="false"></div>
    <button class="icon-btn ${meta.favorite ? "fav-on" : ""}" id="tb-fav" title="Favorite">${icon("star")}</button>
    ${hasOutline ? `<button class="icon-btn ${S.outlineOpen ? "active" : ""}" id="tb-outline" title="Table of contents">${icon("outline")}</button>` : ""}
    <button class="tb-note-btn ${S.notesOpen ? "active" : ""} ${c.hasNote ? "has-note" : ""}" id="tb-notes" title="Companion note (Alt+N)">
      ${icon("note")}<span>Notes</span><span class="note-dot"></span>
    </button>
    ${editable ? `<div class="seg">
        <button class="seg-btn ${S.edit ? "" : "active"}" id="tb-view" title="Preview (Ctrl+E)">${icon("eye")}<span>View</span></button>
        <button class="seg-btn ${S.edit ? "active" : ""}" id="tb-edit" title="Edit (Ctrl+E)">${icon("edit")}<span>Edit</span></button>
      </div>
      <button class="btn primary small" id="tb-save" title="Save (Ctrl+S)" ${S.dirty ? "" : "disabled"} ${S.edit ? "" : "hidden"}>${icon("save")}<span>Save</span></button>` : ""}
    <button class="icon-btn" id="tb-ext" title="Open with default app">${icon("external")}</button>
    <button class="icon-btn" id="tb-more" title="More">${icon("more")}</button>
  </div>`);
  setToolbar(buildNavGroup(), h(`<span class="tb-sep"></span>`), breadcrumb(c.root, c.path), actions);

  const tagInput = $(".tag-input", actions);
  const saveTags = async (tags) => {
    await invoke("set_tags", { root: c.root, path: c.path, tags });
    await loadOverview();
    if (S.current === c) renderToolbarOnly();
  };
  tagInput.addEventListener("keydown", (e) => {
    if ((e.key === "Enter" || e.key === ",") && tagInput.value.trim()) {
      e.preventDefault();
      saveTags([...meta.tags, ...tagInput.value.split(/[,\s]+/)]);
    } else if (e.key === "Backspace" && !tagInput.value && meta.tags.length) saveTags(meta.tags.slice(0, -1));
  });
  actions.querySelectorAll("[data-rm]").forEach((b) => (b.onclick = () => saveTags(meta.tags.filter((t) => t !== b.dataset.rm))));
  $("#tb-fav", actions).onclick = async () => {
    const on = await invoke("toggle_favorite", { root: c.root, path: c.path });
    $("#tb-fav")?.classList.toggle("fav-on", on);
    loadOverview();
  };
  if (hasOutline) $("#tb-outline", actions).onclick = toggleOutline;
  $("#tb-notes", actions).onclick = toggleNotes;
  if (editable) {
    $("#tb-view", actions).onclick = () => setEdit(false);
    $("#tb-edit", actions).onclick = () => setEdit(true);
    $("#tb-save", actions).onclick = () => save();
  }
  $("#tb-ext", actions).onclick = () => invoke("open_external", { root: c.root, path: c.path }).catch((e) => toast(String(e), "error"));
  $("#tb-more", actions).onclick = (e) => {
    const r = e.currentTarget.getBoundingClientRect();
    entryMenu(r.left, r.bottom + 4, { root: c.root, path: c.path, isDir: false, kind: c.kind }, true);
  };

  if (renderFile.skipViewer) return;
  setStatus(`${KIND_LABEL[c.kind] || "File"} · ${fmtSize(node?.size)} · modified ${fmtDate(node?.modified)}`);
  await mountViewer();
}

async function renderToolbarOnly() {
  renderFile.skipViewer = true;
  try { await renderFile(); } finally { renderFile.skipViewer = false; }
}

async function mountViewer() {
  const c = S.current;
  const el = $("#viewer");
  destroyView();
  el.replaceChildren();
  el.className = `viewer kind-${c.kind}`;
  const ctx = {
    root: c.root,
    path: c.path,
    kind: c.kind,
    el,
    theme: theme(),
    edit: S.edit,
    hasLibreOffice: S.hasLibreOffice,
    onDirty: setDirty,
    onStats: (stats) => { if (S.current === c) updateWordStats(stats); },
    onOutlineChange: (items) => {
      if (S.current !== c) return;
      S.outlineItems = Array.isArray(items) ? items : [];
      if (S.outlineOpen) renderOutline();
    },
    onFindCount: (res) => { if (S.current === c) updateFindCount(res); },
    setStatus: (t) => { if (S.current === c) setStatus(t); },
    // Open another file of this library in the editor and jump to a line (LaTeX problems, SyncTeX).
    openFile: async (path, line) => {
      if (S.current !== c) return;
      if (path !== c.path || !S.edit) await openEntry(c.root, path, { edit: true });
      if (line) S.view?.gotoLine?.(line);
    },
  };
  try {
    const ctrl = await openViewer(ctx);
    if (S.current !== c) { ctrl?.destroy?.(); return; }
    S.view = ctrl;
    if (ctrl?.getWordStats) {
      try { updateWordStats(ctrl.getWordStats()); } catch { /* ignore */ }
    }
    if (ctrl?.getOutline) {
      try { S.outlineItems = ctrl.getOutline() || []; } catch { /* ignore */ }
    }
  } catch (e) {
    console.error(e);
    el.replaceChildren(h(`<div class="empty-state"><h2>Couldn't open this file</h2><p class="muted">${esc(e?.message || e)}</p></div>`));
  }
}

async function rerenderView() {
  if (S.current && !S.current.isDir && !S.current.tag) await mountViewer();
}

async function setEdit(on) {
  if (!S.current || S.current.isDir || on === S.edit || !EDITABLE.has(S.current.kind)) return;
  if (!on && !(await confirmLeave())) return;
  S.edit = on;
  setDirty(false);
  await renderFile();
}

async function save({ silent = false } = {}) {
  if (!S.view?.save || !S.dirty || S.savingNow) return true;
  clearTimeout(S.autosaveTimer);
  S.savingNow = true;
  try {
    const r = await S.view.save();
    if (r === false) return false;
    const n = S.current ? findNode(S.current.root, S.current.path) : null;
    if (!silent) toast("Saved");
    else setSavedHint();
    if (n && S.current) S.current.modified = n.modified;
    return true;
  } catch (e) {
    toast("Save failed: " + e, "error");
    return false;
  } finally {
    S.savingNow = false;
  }
}

function setSavedHint() {
  const el = $("#status-note-saved");
  if (!el) return;
  const now = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  el.textContent = `Saved ${now}`;
  setTimeout(() => { if (el.textContent === `Saved ${now}`) el.textContent = ""; }, 2800);
}

function showMissing() {
  destroyView();
  setToolbar(buildNavGroup(), h(`<span class="tb-sep"></span>`), h(`<div class="breadcrumb"><span class="crumb current">${esc(baseName(S.current.path))}</span></div>`));
  $("#viewer").replaceChildren(h(`<div class="empty-state"><h2>This file was moved or deleted</h2><p class="muted">It no longer exists in the library.</p></div>`));
  S.current = null;
  setStatus("");
  syncNotesDrawer();
}

// ================================================================== companion notes drawer

function initNotesDrawer() {
  const drawer = $("#notes-drawer");
  const rz = $("#notes-resizer");
  if (!drawer || !rz) return;

  drawer.innerHTML = `
    <div class="notes-head">
      <div class="notes-title">
        <strong>Companion note</strong>
        <span id="notes-file-label">No file selected</span>
      </div>
      <div class="seg">
        <button class="seg-btn active" id="notes-mode-edit" title="Edit note">${icon("edit")}</button>
        <button class="seg-btn" id="notes-toggle-preview" title="Preview note">${icon("eye")}</button>
      </div>
      <button class="icon-btn small" id="notes-close" title="Close notes (Alt+N)">${icon("x")}</button>
    </div>
    <div class="notes-body">
      <textarea id="notes-editor" class="notes-editor" placeholder="Notes on this file, in Markdown" spellcheck="true"></textarea>
      <div id="notes-preview" class="notes-preview" hidden></div>
    </div>
    <div class="notes-foot">
      <span id="notes-status">Ready</span>
      <span>Markdown</span>
    </div>
  `;

  const ed = $("#notes-editor", drawer);
  const setPreview = (on) => {
    S.notesPreview = on;
    $("#notes-mode-edit", drawer).classList.toggle("active", !on);
    $("#notes-toggle-preview", drawer).classList.toggle("active", on);
    ed.hidden = on;
    $("#notes-preview", drawer).hidden = !on;
    if (on) renderNotesPreview();
  };
  $("#notes-mode-edit", drawer).onclick = () => setPreview(false);
  $("#notes-toggle-preview", drawer).onclick = () => setPreview(!S.notesPreview);
  $("#notes-close", drawer).onclick = () => toggleNotes(false);

  ed.addEventListener("input", () => {
    if (!S.notesTarget) return;
    S.notesBody = ed.value;
    S.notesDirty = true;
    setNotesStatus("Saving…");
    clearTimeout(S.notesSaveTimer);
    const target = { ...S.notesTarget };
    S.notesSaveTimer = setTimeout(() => saveNoteNow(target, S.notesBody), 600);
  });

  // Resizer (drag left edge of right-hand drawer)
  rz.addEventListener("pointerdown", (e) => {
    rz.setPointerCapture(e.pointerId);
    document.body.classList.add("resizing-notes");
    const move = (ev) => {
      const w = Math.min(480, Math.max(280, window.innerWidth - ev.clientX));
      S.notesWidth = w;
      document.documentElement.style.setProperty("--notes-w", w + "px");
    };
    rz.addEventListener("pointermove", move);
    rz.addEventListener("pointerup", () => {
      rz.removeEventListener("pointermove", move);
      document.body.classList.remove("resizing-notes");
      localStorage.setItem("notesWidth", String(S.notesWidth));
    }, { once: true });
  });

  applyNotesVisibility();
}

function setNotesStatus(text) {
  const el = $("#notes-status");
  if (el) el.textContent = text;
}

function applyNotesVisibility() {
  const drawer = $("#notes-drawer");
  const rz = $("#notes-resizer");
  const show = S.notesOpen && !!S.current && !S.current.tag && !S.current.isDir;
  if (drawer) drawer.hidden = !show;
  if (rz) rz.hidden = !show;
  $("#tb-notes")?.classList.toggle("active", show);
}

function toggleNotes(force) {
  S.notesOpen = typeof force === "boolean" ? force : !S.notesOpen;
  localStorage.setItem("notesOpen", S.notesOpen ? "1" : "0");
  applyNotesVisibility();
  if (S.notesOpen) {
    syncNotesDrawer();
    setTimeout(() => { if (!S.notesPreview) $("#notes-editor")?.focus(); }, 0);
  }
}

async function renderNotesPreview() {
  const pv = $("#notes-preview");
  if (!pv) return;
  const txt = (S.notesBody || "").trim();
  if (!txt) {
    pv.innerHTML = `<p class="notes-preview-empty">No companion note yet.</p>`;
    return;
  }
  try {
    pv.innerHTML = await invoke("render_markdown", { text: S.notesBody });
  } catch {
    pv.textContent = S.notesBody;
  }
}

async function flushNotesSave() {
  if (!S.notesDirty || !S.notesTarget) return;
  clearTimeout(S.notesSaveTimer);
  await saveNoteNow({ ...S.notesTarget }, S.notesBody);
}

async function saveNoteNow(target, body) {
  try {
    const hasNote = await invoke("save_file_note", { root: target.root, path: target.path, body });
    const now = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    if (S.notesTarget && S.notesTarget.root === target.root && S.notesTarget.path === target.path) {
      S.notesDirty = false;
      S.notesSavedAt = now;
      setNotesStatus(hasNote ? `Saved ${now}` : "Empty");
    }
    if (S.current && !S.current.tag && S.current.root === target.root && S.current.path === target.path) {
      S.current.hasNote = !!hasNote;
      $("#tb-notes")?.classList.toggle("has-note", !!hasNote);
    }
  } catch (e) {
    setNotesStatus("Save failed");
    toast("Couldn't save companion note: " + e, "error");
  }
}

async function syncNotesDrawer() {
  applyNotesVisibility();
  const c = S.current;
  if (!c || c.tag || c.isDir) {
    S.notesTarget = null;
    return;
  }
  const label = $("#notes-file-label");
  if (label) label.textContent = baseName(c.path);
  if (!S.notesOpen) {
    S.notesTarget = { root: c.root, path: c.path };
    return;
  }
  const target = { root: c.root, path: c.path };
  S.notesTarget = target;
  S.notesDirty = false;
  setNotesStatus("Loading…");
  const ed = $("#notes-editor");
  if (ed) ed.value = "";
  try {
    const body = await invoke("get_file_note", { root: target.root, path: target.path });
    if (!S.notesTarget || S.notesTarget.root !== target.root || S.notesTarget.path !== target.path) return;
    S.notesBody = body || "";
    if (ed) ed.value = S.notesBody;
    const has = S.notesBody.trim().length > 0;
    c.hasNote = has;
    $("#tb-notes")?.classList.toggle("has-note", has);
    setNotesStatus(has ? "Saved" : "Empty");
    if (S.notesPreview) renderNotesPreview();
  } catch {
    setNotesStatus("Unavailable");
  }
}

// ================================================================== universal Ctrl+F find bar

function initFindBar() {
  const bar = $("#find-bar");
  if (!bar) return;
  bar.innerHTML = `
    ${icon("search")}
    <input id="find-input" placeholder="Find" spellcheck="false" autocomplete="off">
    <span id="find-count" class="find-count"></span>
    <button class="icon-btn" id="find-prev" title="Previous match (Shift+Enter)">${icon("chevronUp")}</button>
    <button class="icon-btn" id="find-next" title="Next match (Enter)">${icon("chevronDown")}</button>
    <button class="icon-btn" id="find-close" title="Close (Esc)">${icon("x")}</button>
  `;
  const input = $("#find-input", bar);
  const runFresh = debounce(async () => {
    const q = input.value;
    S.findQuery = q;
    if (!q) {
      S.view?.clearFind?.();
      updateFindCount(null);
      return;
    }
    const res = await S.view?.find?.(q, { forward: true, again: false });
    if (res) updateFindCount(res);
  }, 100);

  input.addEventListener("input", runFresh);
  input.addEventListener("keydown", async (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      const q = input.value;
      if (!q) return;
      const res = await S.view?.find?.(q, { forward: !e.shiftKey, again: true });
      if (res) updateFindCount(res);
    } else if (e.key === "Escape") {
      e.preventDefault();
      closeFind();
    }
  });
  $("#find-prev", bar).onclick = async () => {
    if (!input.value) return;
    const res = await S.view?.find?.(input.value, { forward: false, again: true });
    if (res) updateFindCount(res);
  };
  $("#find-next", bar).onclick = async () => {
    if (!input.value) return;
    const res = await S.view?.find?.(input.value, { forward: true, again: true });
    if (res) updateFindCount(res);
  };
  $("#find-close", bar).onclick = () => closeFind();
}

function updateFindCount(res) {
  const el = $("#find-count");
  if (!el) return;
  if (!res || !S.findQuery) { el.textContent = ""; return; }
  el.textContent = res.total ? `${res.current}/${res.total}` : "0/0";
}

function openFind() {
  if (!S.view?.find) return false;
  const bar = $("#find-bar");
  if (!bar) return false;
  S.findOpen = true;
  bar.hidden = false;
  const input = $("#find-input", bar);
  input.focus();
  input.select();
  if (input.value) {
    Promise.resolve(S.view.find(input.value, { forward: true, again: false })).then((r) => r && updateFindCount(r));
  }
  return true;
}

function closeFind({ silent = false } = {}) {
  const bar = $("#find-bar");
  if (bar) bar.hidden = true;
  if (!silent) {
    try { S.view?.clearFind?.(); } catch { /* ignore */ }
  }
  S.findOpen = false;
  S.findQuery = "";
  updateFindCount(null);
}

// ================================================================== TOC outline popover

function toggleOutline() {
  S.outlineOpen = !S.outlineOpen;
  const pop = $("#toc-popover");
  if (!pop) return;
  pop.hidden = !S.outlineOpen;
  $("#tb-outline")?.classList.toggle("active", S.outlineOpen);
  if (S.outlineOpen) {
    if (S.view?.getOutline) {
      try { S.outlineItems = S.view.getOutline() || []; } catch { /* ignore */ }
    }
    renderOutline();
  }
}

function closeOutline() {
  S.outlineOpen = false;
  const pop = $("#toc-popover");
  if (pop) pop.hidden = true;
  $("#tb-outline")?.classList.remove("active");
}

function renderOutline() {
  const pop = $("#toc-popover");
  if (!pop) return;
  const items = S.outlineItems || [];
  pop.innerHTML = `
    <div class="outline-head">
      <span>Outline</span>
      <button class="icon-btn small" id="toc-close" title="Close">${icon("x")}</button>
    </div>
    <div class="outline-list">
      ${items.length
        ? items.map((it, i) => `<button class="outline-item lvl-${Math.min(4, Math.max(1, it.level || 1))}" data-idx="${esc(it.index ?? i)}" data-slug="${esc(it.slug ?? "")}" title="${esc(it.text)}">${esc(it.text)}</button>`).join("")
        : `<div class="outline-empty">No headings (h1–h4) found.</div>`}
    </div>
  `;
  $("#toc-close", pop).onclick = closeOutline;
  pop.querySelectorAll(".outline-item").forEach((b) => {
    b.onclick = () => {
      const target = b.dataset.slug || Number(b.dataset.idx);
      S.view?.jumpToHeading?.(Number.isNaN(Number(b.dataset.idx)) ? target : Number(b.dataset.idx));
      closeOutline();
    };
  });
}

// ================================================================== folder view (sort & filter)

function renderFolder() {
  const c = S.current;
  const node = findNode(c.root, c.path);
  if (!node) return showHome();
  destroyView();
  const actions = h(`<div class="tb-actions">
    <button class="btn small" id="fd-note">${icon("plus")}<span>New note</span></button>
    <button class="btn small" id="fd-folder">${icon("folder")}<span>New folder</span></button>
    <button class="btn small" id="fd-import">${icon("import")}<span>Import</span></button>
    <button class="icon-btn" id="fd-more" title="More">${icon("more")}</button>
  </div>`);
  setToolbar(buildNavGroup(), h(`<span class="tb-sep"></span>`), breadcrumb(c.root, c.path), actions);
  $("#fd-note", actions).onclick = () => newNote(c.root, c.path);
  $("#fd-folder", actions).onclick = () => newFolder(c.root, c.path);
  $("#fd-import", actions).onclick = () => importDialog(c.root, c.path);
  $("#fd-more", actions).onclick = (e) => {
    const r = e.currentTarget.getBoundingClientRect();
    entryMenu(r.left, r.bottom + 4, { root: c.root, path: c.path, isDir: true, kind: "folder" }, true);
  };

  const kids = node.children || [];
  const el = $("#viewer");
  el.className = "viewer kind-folder";
  const files = countFiles(kids);
  setStatus(`${kids.filter((k) => k.is_dir).length} folders · ${files} files in total`);
  if (!kids.length) {
    el.replaceChildren(h(`<div class="empty-state">
      <div class="big-icon">${icon("folderOpen")}</div>
      <h2>${esc(node.name)} is empty</h2>
      <p class="muted">Create a note, or drag files here from your file manager.</p>
      <div class="row-btns"><button class="btn primary" data-a="note">${icon("plus")} New note</button><button class="btn" data-a="import">${icon("import")} Import files</button></div>
    </div>`));
    $("[data-a=note]", el).onclick = () => newNote(c.root, c.path);
    $("[data-a=import]", el).onclick = () => importDialog(c.root, c.path);
    return;
  }
  el.replaceChildren(fileList(kids.map((k) => ({ ...k, root: c.root })), node.name));
}

function sortEntries(entries) {
  const { col, dir } = S.folderSort;
  const mul = dir === "asc" ? 1 : -1;
  return [...entries].sort((a, b) => {
    const ad = a.is_dir || a.kind === "folder" ? 0 : 1;
    const bd = b.is_dir || b.kind === "folder" ? 0 : 1;
    if (ad !== bd) return ad - bd;
    if (col === "type") return mul * (KIND_LABEL[a.kind] || "File").localeCompare(KIND_LABEL[b.kind] || "File") || a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });
    if (col === "size") {
      const av = ad === 0 ? countFiles(a.children) : (a.size || 0);
      const bv = bd === 0 ? countFiles(b.children) : (b.size || 0);
      return mul * (av - bv);
    }
    if (col === "modified") return mul * ((a.modified || 0) - (b.modified || 0));
    return mul * a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" });
  });
}

function fileList(entries, title, subtitle = "") {
  const wrap = h(`<div class="folder-view">
    <div class="folder-header">
      <div>
        <h1>${esc(title)}</h1>
        ${subtitle ? `<p class="folder-sub">${esc(subtitle)}</p>` : ""}
      </div>
      <div class="folder-filter">
        ${icon("search")}
        <input id="folder-filter-input" placeholder="Filter" value="${esc(S.folderFilter)}" spellcheck="false" autocomplete="off">
        <button class="folder-filter-clear" id="folder-filter-clear" title="Clear filter" ${S.folderFilter ? "" : "hidden"}>${icon("x")}</button>
      </div>
    </div>
    <div class="file-list"></div>
  </div>`);

  const list = $(".file-list", wrap);
  const filterInput = $("#folder-filter-input", wrap);
  const clearBtn = $("#folder-filter-clear", wrap);

  const draw = () => {
    const q = S.folderFilter.trim().toLowerCase();
    const filtered = q ? entries.filter((n) => n.name.toLowerCase().includes(q) || n.path.toLowerCase().includes(q)) : entries;
    const sorted = sortEntries(filtered);
    const colBtn = (id, label) => {
      const active = S.folderSort.col === id;
      const arrow = active ? icon(S.folderSort.dir === "asc" ? "sortAsc" : "sortDesc", "sort-arrow") : "";
      return `<button class="sort-col ${active ? "active" : ""}" data-sort="${id}"><span>${label}</span>${arrow}</button>`;
    };
    list.innerHTML = `
      <div class="fl-head">
        ${colBtn("name", "Name")}
        ${colBtn("type", "Type")}
        ${colBtn("size", "Size")}
        ${colBtn("modified", "Modified")}
      </div>
      ${sorted.length
        ? sorted.map((n) => `<div class="fl-row" data-root="${n.root}" data-path="${esc(n.path)}" data-dir="${n.is_dir || n.kind === "folder" ? 1 : 0}" data-kind="${n.kind}">
            <span class="fl-name">${kindIcon(n.kind)}<span>${esc(n.name)}</span>${n.showPath ? `<small>${esc(rootName(n.root))} / ${esc(parentPath(n.path))}</small>` : ""}</span>
            <span class="muted">${KIND_LABEL[n.kind] || "File"}</span>
            <span class="muted">${n.is_dir ? countFiles(n.children) + " items" : fmtSize(n.size)}</span>
            <span class="muted">${fmtDate(n.modified)}</span>
          </div>`).join("")
        : `<div class="fl-empty">No items match “${esc(S.folderFilter)}”.</div>`}
    `;
    list.querySelectorAll("[data-sort]").forEach((btn) => {
      btn.onclick = () => {
        const col = btn.dataset.sort;
        if (S.folderSort.col === col) S.folderSort.dir = S.folderSort.dir === "asc" ? "desc" : "asc";
        else { S.folderSort.col = col; S.folderSort.dir = col === "modified" || col === "size" ? "desc" : "asc"; }
        draw();
      };
    });
  };

  filterInput.addEventListener("input", () => {
    S.folderFilter = filterInput.value;
    clearBtn.hidden = !S.folderFilter;
    draw();
  });
  clearBtn.onclick = () => {
    S.folderFilter = "";
    filterInput.value = "";
    clearBtn.hidden = true;
    draw();
    filterInput.focus();
  };

  list.addEventListener("click", (e) => {
    if (S.justDragged || e.target.closest("[data-sort]")) return;
    const row = e.target.closest(".fl-row");
    if (!row) return;
    const t = rowTarget(row);
    revealInTree(t.root, t.path);
    if (t.isDir) { S.expanded.add(key(t.root, t.path)); saveExpanded(); }
    openEntry(t.root, t.path, t);
  });
  list.addEventListener("contextmenu", (e) => {
    const row = e.target.closest(".fl-row");
    if (row) { e.preventDefault(); entryMenu(e.clientX, e.clientY, rowTarget(row)); }
  });
  enableDragMove(list);
  draw();
  return wrap;
}

async function openTag(tag) {
  if (!(await confirmLeave())) return;
  await flushNotesSave();
  destroyView();
  S.current = { tag };
  S.folderFilter = "";
  setDirty(false);
  pushHistory({ tag });
  setActiveRow();
  renderOverview();
  renderTabs();
  syncNotesDrawer();
  const entries = await invoke("files_with_tag", { tag });
  const rows = entries.map((e) => {
    const n = findNode(e.root, e.path) || {};
    return { ...n, ...e, is_dir: e.kind === "folder", showPath: true };
  });
  setToolbar(buildNavGroup(), h(`<span class="tb-sep"></span>`), h(`<nav class="breadcrumb"><span class="crumb current">${icon("tag")}#${esc(tag)}</span></nav>`));
  $("#viewer").className = "viewer kind-folder";
  $("#viewer").replaceChildren(fileList(rows, `#${tag}`, `${rows.length} item${rows.length === 1 ? "" : "s"} tagged`));
  setStatus("");
}

function showHome() {
  destroyView();
  S.current = null;
  setDirty(false);
  setActiveRow();
  renderTabs();
  syncNotesDrawer();
  setToolbar(buildNavGroup(), h(`<span class="tb-sep"></span>`), h(`<nav class="breadcrumb"><span class="crumb current">NoteDeck</span></nav>`));
  const v = $("#viewer");
  v.className = "viewer";
  if (!S.config.roots.length) {
    v.replaceChildren(h(`<div class="empty-state welcome">
      <img src="icon.png" class="welcome-logo" alt="">
      <h1>Welcome to NoteDeck</h1>
      <p class="muted">Pick the folder where you keep your notes. Its subfolders become your categories, and NoteDeck renders HTML, Markdown, PDF, Word, Excel, PowerPoint and code files locally.</p>
      <button class="btn primary big" id="welcome-add">${icon("folderOpen")} Choose your notes folder</button>
      <p class="muted small">Tip: you can also drag a folder onto this window.</p>
    </div>`));
    $("#welcome-add").onclick = addRoot;
  } else {
    const recent = S.overview.recent;
    v.replaceChildren(h(`<div class="empty-state">
      <img src="icon.png" class="welcome-logo" alt="">
      <h2>Select a note from the sidebar</h2>
      <p class="muted">or press <kbd>Ctrl K</kbd> to search everything.</p>
      ${recent.length ? `<div class="recent-cards">${recent.slice(0, 6).map((e) => `<button class="recent-card" data-root="${e.root}" data-path="${esc(e.path)}">${kindIcon(e.kind)}<span>${esc(e.name)}</span></button>`).join("")}</div>` : ""}
    </div>`));
    v.querySelectorAll(".recent-card").forEach((b) => (b.onclick = () => { revealInTree(+b.dataset.root, b.dataset.path); openEntry(+b.dataset.root, b.dataset.path); }));
  }
  setStatus("");
}

// ================================================================== organize actions

function entryMenu(x, y, t, fromToolbar = false) {
  const items = [];
  const isRoot = t.path === "";
  if (!fromToolbar) items.push({ label: "Open", icon: t.isDir ? "folderOpen" : "eye", action: () => { revealInTree(t.root, t.path); openEntry(t.root, t.path, t); } });
  if (!t.isDir && EDITABLE.has(t.kind)) items.push({ label: "Edit", icon: "edit", hint: "Ctrl+E", action: () => openEntry(t.root, t.path, { ...t, edit: true }) });
  if (!t.isDir) items.push({ label: "Companion note", icon: "note", hint: "Alt+N", action: async () => { if (!sameTarget(S.current, t)) await openEntry(t.root, t.path, t); toggleNotes(true); } });
  if (t.isDir) {
    items.push("-",
      { label: "New note…", icon: "plus", hint: "Ctrl+N", action: () => newNote(t.root, t.path) },
      { label: "New folder…", icon: "folder", action: () => newFolder(t.root, t.path) },
      { label: "Import files…", icon: "import", action: () => importDialog(t.root, t.path) });
  }
  items.push("-");
  if (!t.isDir) items.push({ label: "Open with default app", icon: "external", action: () => invoke("open_external", { root: t.root, path: t.path }).catch((e) => toast(String(e), "error")) });
  items.push({ label: "Show in file manager", icon: "folderOpen", action: () => invoke("reveal", { root: t.root, path: t.path }).catch((e) => toast(String(e), "error")) });
  if (!isRoot) {
    items.push({ label: "Toggle favorite", icon: "star", action: async () => { const on = await invoke("toggle_favorite", { root: t.root, path: t.path }); toast(on ? "Added to favorites" : "Removed from favorites"); loadOverview(); if (S.current?.path === t.path) $("#tb-fav")?.classList.toggle("fav-on", on); } });
    items.push("-",
      { label: "Rename…", icon: "edit", hint: "F2", action: () => renameEntry(t.root, t.path) },
      { label: "Move to trash", icon: "trash", danger: true, action: () => trashEntry(t.root, t.path, t.isDir) });
  } else {
    items.push("-",
      { label: "Rename library…", icon: "edit", action: async () => { const n = await promptText("Rename library", "Display name", rootName(t.root)); if (n) { await invoke("rename_root", { id: t.root, name: n }); await refreshAll(); if (S.current?.isDir) renderFolder(); } } },
      { label: "Rebuild search index", icon: "refresh", action: async () => { await invoke("reindex", { root: t.root }); toast("Re-indexing in the background…"); } },
      { label: "Remove from NoteDeck", icon: "x", danger: true, action: () => removeRoot(t.root) });
  }
  contextMenu(x, y, items);
}

async function addRoot() {
  const path = await invoke("pick_folder");
  if (!path) return;
  try {
    const r = await invoke("add_root", { path });
    await refreshAll();
    toast(`Added library “${r.name}” — indexing in the background`);
    openEntry(r.id, "", { isDir: true });
  } catch (e) { toast(String(e), "error"); }
}

async function removeRoot(id) {
  const ok = await confirmBox("Remove library?", `“${rootName(id)}” will be removed from NoteDeck. Your files stay on disk untouched.`, "Remove");
  if (!ok) return;
  await invoke("remove_root", { id });
  S.trees.delete(id);
  S.tabs = S.tabs.filter((t) => t.root !== id);
  S.history = S.history.filter((h) => h.tag || h.root !== id);
  S.histIdx = Math.min(S.histIdx, S.history.length - 1);
  persistTabs();
  if (S.current?.root === id) S.current = null;
  await refreshAll();
  showHome();
}

async function newNote(root, parent) {
  const r = await modal({
    title: "New note",
    fields: [
      { name: "name", label: "Name", value: "Untitled" },
      { name: "kind", label: "Type", type: "select", value: localStorage.getItem("noteKind") || "md", options: [
        { value: "md", label: "Markdown (.md)" },
        { value: "html", label: "HTML page (.html)" },
        { value: "txt", label: "Plain text (.txt)" },
        { value: "tex", label: "LaTeX — article (.tex)" },
        { value: "tex-notes", label: "LaTeX — lecture notes with theorems (.tex)" },
        { value: "tex-beamer", label: "LaTeX — Beamer slides (.tex)" },
        { value: "tex-letter", label: "LaTeX — letter (.tex)" },
      ] },
    ],
    buttons: [{ label: "Cancel", value: null }, { label: "Create", value: "ok", primary: true }],
  });
  if (!r || !r.values.name.trim()) return;
  localStorage.setItem("noteKind", r.values.kind);
  try {
    const path = await invoke("create_note", { root, parent, name: r.values.name, kind: r.values.kind });
    await loadTree(root);
    revealInTree(root, path);
    renderTrees(); // a new file was added to the tree
    await openEntry(root, path, { edit: true });
  } catch (e) { toast(String(e), "error"); }
}

async function newFolder(root, parent) {
  const name = await promptText("New folder", "Folder name", "New folder");
  if (!name) return;
  try {
    const path = await invoke("create_folder", { root, parent, name });
    await loadTree(root);
    revealInTree(root, path + "/x");
    renderTrees();
    if (S.current?.isDir && S.current.root === root && S.current.path === parent) renderFolder();
  } catch (e) { toast(String(e), "error"); }
}

async function importDialog(root, dir) {
  const files = await invoke("pick_files");
  if (files.length) importPaths(root, dir, files);
}

/** Keep open item, viewer controller, tabs, history, and companion note bound after rename/move. */
function remapPaths(oldRoot, oldPath, newRoot, newPath) {
  const mapOne = (r, p) => {
    if (r !== oldRoot) return null;
    if (p === oldPath) return { root: newRoot, path: newPath };
    if (p.startsWith(oldPath + "/")) return { root: newRoot, path: newPath + p.slice(oldPath.length) };
    return null;
  };
  for (const t of S.tabs) {
    const m = mapOne(t.root, t.path);
    if (m) { t.root = m.root; t.path = m.path; }
  }
  persistTabs();
  for (const item of S.history) {
    if (item.tag) continue;
    const m = mapOne(item.root, item.path);
    if (m) { item.root = m.root; item.path = m.path; }
  }
  if (S.notesTarget) {
    const m = mapOne(S.notesTarget.root, S.notesTarget.path);
    if (m) {
      S.notesTarget.root = m.root;
      S.notesTarget.path = m.path;
      const lbl = $("#notes-file-label");
      if (lbl) lbl.textContent = baseName(m.path);
    }
  }
  const c = S.current;
  if (!c || c.tag) return false;
  const mc = mapOne(c.root, c.path);
  if (!mc) return false;
  c.root = mc.root;
  c.path = mc.path;
  localStorage.setItem("last", JSON.stringify({ root: mc.root, path: mc.path }));
  // Critical: keep live viewer controller path updated so Ctrl+S always writes to the new path.
  if (oldRoot === newRoot) {
    try { S.view?.setPath?.(mc.path); } catch { /* ignore */ }
  }
  return true;
}

function remapExpanded(root, oldPath, newPath) {
  const next = new Set();
  for (const k of S.expanded) {
    const [r, ...rest] = k.split(":");
    const p = rest.join(":");
    if (+r === root && (p === oldPath || p.startsWith(oldPath + "/"))) next.add(key(root, newPath + p.slice(oldPath.length)));
    else next.add(k);
  }
  S.expanded = next;
  saveExpanded();
}

async function renameEntry(root, path) {
  const name = await promptText("Rename", "New name", baseName(path));
  if (!name || name === baseName(path)) return;
  await flushNotesSave();
  try {
    const oldKind = S.current && !S.current.tag && S.current.root === root && S.current.path === path ? S.current.kind : null;
    const np = await invoke("rename_entry", { root, path, newName: name });
    remapExpanded(root, path, np);
    const moved = remapPaths(root, path, root, np);
    await loadTree(root);
    if (moved) {
      const n = findNode(root, S.current.path);
      if (n) {
        S.current.kind = n.kind;
        const tab = S.tabs.find((t) => t.root === root && t.path === S.current.path);
        if (tab) tab.kind = n.kind;
      }
      const kindChanged = oldKind && n && oldKind !== n.kind;
      if (kindChanged) {
        if (S.dirty) await save({ silent: true });
        await renderFile();
      } else {
        S.current.isDir ? renderFolder() : renderToolbarOnly();
      }
    }
    renderTrees();
    renderTabs();
    loadOverview();
  } catch (e) { toast(String(e), "error"); }
}

async function moveEntry(root, path, destDir) {
  await flushNotesSave();
  try {
    const np = await invoke("move_entry", { root, path, destDir });
    remapExpanded(root, path, np);
    const moved = remapPaths(root, path, root, np);
    S.expanded.add(key(root, destDir));
    revealInTree(root, np);
    await loadTree(root);
    renderTrees();
    renderTabs();
    loadOverview();
    if (moved) S.current.isDir ? renderFolder() : renderToolbarOnly();
    else if (S.current?.isDir && S.current.root === root) renderFolder();
    toast(`Moved to ${destDir || rootName(root)}`);
  } catch (e) { toast(String(e), "error"); }
}

async function moveEntryCrossRoot(srcRoot, srcPath, destRoot, destDir) {
  await flushNotesSave();
  const c = S.current;
  const movingCurrent = c && !c.tag && c.root === srcRoot && (c.path === srcPath || c.path.startsWith(srcPath + "/"));
  if (movingCurrent && S.dirty) {
    const ok = await save({ silent: true });
    if (!ok) return;
  }
  const rootObj = S.config.roots.find((r) => r.id === srcRoot);
  if (!rootObj) return;
  const sep = rootObj.path.includes("\\") ? "\\" : "/";
  const absSrc = rootObj.path.replace(/[\\/]+$/, "") + sep + srcPath.replace(/\//g, sep);
  try {
    const added = await invoke("import_files", { root: destRoot, destDir, files: [absSrc], mode: "move" });
    const np = added[0];
    if (!np) return;
    const moved = remapPaths(srcRoot, srcPath, destRoot, np);
    revealInTree(destRoot, np);
    await Promise.all([loadTree(srcRoot), loadTree(destRoot)]);
    renderTrees();
    renderTabs();
    loadOverview();
    if (moved) {
      if (S.current.isDir) renderFolder();
      else await renderFile(); // remount so viewer binds to new root id
      syncNotesDrawer();
    } else if (S.current?.isDir && (S.current.root === srcRoot || S.current.root === destRoot)) {
      renderFolder();
    }
    toast(`Moved to ${rootName(destRoot)}${destDir ? " / " + destDir : ""}`);
  } catch (e) { toast(String(e), "error"); }
}

async function trashEntry(root, path, isDir) {
  const ok = await confirmBox("Move to trash?", `“${baseName(path)}”${isDir ? " and everything inside it" : ""} will be moved to the system trash. You can restore it from there.`, "Move to trash", true);
  if (!ok) return;
  await flushNotesSave();
  try {
    await invoke("trash_entry", { root, path });
    S.tabs = S.tabs.filter((t) => !(t.root === root && (t.path === path || t.path.startsWith(path + "/"))));
    persistTabs();
    const c = S.current;
    const affected = c && !c.tag && c.root === root && (c.path === path || c.path.startsWith(path + "/"));
    if (affected) { S.dirty = false; S.current = null; }
    await loadTree(root);
    renderTrees();
    renderTabs();
    loadOverview();
    if (affected) openEntry(root, parentPath(path), { isDir: true });
    else if (c?.isDir && c.root === root) renderFolder();
    toast("Moved to trash");
  } catch (e) { toast(String(e), "error"); }
}

// ================================================================== search

let searchSel = 0;
let searchResults = [];

function openSearch() {
  const ov = $("#search-overlay");
  ov.classList.add("open");
  const input = $("#search-input");
  input.select();
  input.focus();
  runSearch();
}
function closeSearch() { $("#search-overlay").classList.remove("open"); }

const runSearch = debounce(async () => {
  const q = $("#search-input").value.trim();
  const list = $("#search-results");
  if (!q) {
    searchResults = S.overview.recent.map((e) => ({ ...e, isDir: e.kind === "folder", section: "Recent" }));
  } else {
    // One ranked list from Rust: name matches, then content and companion-note hits.
    let hits = [];
    try { hits = await invoke("search", { query: q }); } catch { /* ignore */ }
    if ($("#search-input").value.trim() !== q) return; // a newer query is on its way
    const SECTION = { name: "Files & folders", file: "In notes", note: "Companion notes" };
    searchResults = hits.map((hh) => ({ ...hh, isDir: hh.is_dir, section: SECTION[hh.source] || "In notes" }));
  }
  searchSel = 0;
  let lastSection = "";
  list.innerHTML = searchResults.length
    ? searchResults
        .map((r, i) => {
          const sec = r.section !== lastSection ? `<div class="sr-section">${r.section}</div>` : "";
          lastSection = r.section;
          const badge = r.source === "note" ? `<span class="sr-badge">Note</span>` : "";
          return `${sec}<div class="sr ${i === 0 ? "sel" : ""}" data-i="${i}">
            ${kindIcon(r.kind)}<div class="sr-body"><div class="sr-name">${esc(r.name)}${badge}<span class="sr-path">${esc(rootName(r.root))}${r.path.includes("/") ? " / " + esc(parentPath(r.path)) : ""}</span></div>
            ${r.snippet ? `<div class="sr-snip">${r.snippet}</div>` : ""}</div></div>`;
        })
        .join("")
    : `<div class="sr-empty">${q ? "No results." : "Type to search names, note contents, and companion notes."}</div>`;
}, 120);

function pickSearch(i) {
  const r = searchResults[i];
  if (!r) return;
  closeSearch();
  revealInTree(r.root, r.path);
  openEntry(r.root, r.path, { isDir: r.isDir, kind: r.kind }).then(() => {
    if (r.source === "note") toggleNotes(true);
  });
}

function bindSearch() {
  const input = $("#search-input");
  input.addEventListener("input", runSearch);
  input.addEventListener("keydown", (e) => {
    const n = searchResults.length;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      searchSel = (searchSel + (e.key === "ArrowDown" ? 1 : -1) + n) % Math.max(n, 1);
      document.querySelectorAll(".sr").forEach((el) => el.classList.toggle("sel", +el.dataset.i === searchSel));
      document.querySelector(".sr.sel")?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter") { e.preventDefault(); pickSearch(searchSel); }
    else if (e.key === "Escape") closeSearch();
  });
  $("#search-results").addEventListener("click", (e) => { const r = e.target.closest(".sr"); if (r) pickSearch(+r.dataset.i); });
  $("#search-overlay").addEventListener("mousedown", (e) => { if (e.target.id === "search-overlay") closeSearch(); });
  $("#search-trigger").onclick = openSearch;
}

// ================================================================== settings

async function openSettings() {
  const engines = await invoke("latex_engines").catch(() => []);
  const have = Object.fromEntries(engines.map((e) => [e.name, e.available]));
  const engineLabel = (name, label) => `${label}${name in have && !have[name] ? " — not installed" : ""}`;
  const r = await modal({
    title: "Settings",
    message: `Libraries: ${S.config.roots.map((rt) => `<b>${esc(rt.name)}</b> <span class="muted">${esc(rt.path)}</span>`).join("<br>") || "none"}<br><span class="muted small">Right-click a library in the sidebar to rename or remove it.</span><br><span class="muted small">Themes: import a JSON file with <code>name</code>, <code>base</code>, <code>colors</code>, <code>fonts</code> and <code>radius</code>. Examples are in the <code>themes</code> folder of the source.</span>`,
    fields: [
      { name: "theme", label: "Theme", type: "select", value: S.config.theme, options: [
        { value: "system", label: "Follow system" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" },
        ...(S.config.custom_themes || []).map((t) => ({ value: `custom:${t.id}`, label: `${t.name} (custom, ${t.base})` })),
      ] },
      { name: "font", label: "Editor font size", type: "select", value: String(S.config.font_size), options: [12, 13, 14, 15, 16, 18, 20, 22].map((n) => ({ value: String(n), label: n + " px" })) },
      { name: "defaultMode", label: "Default editor mode", type: "select", value: S.config.default_editor_mode || "view", options: [{ value: "view", label: "View (preview)" }, { value: "edit", label: "Edit" }] },
      { name: "autosave", label: "Autosave changes after 1.5s", type: "checkbox", value: S.config.autosave !== false },
      { name: "latexEngine", label: "LaTeX engine", type: "select", value: S.config.latex_engine || "auto", options: [
        { value: "auto", label: "Automatic (Tectonic if bundled, else installed TeX)" },
        { value: "tectonic", label: engineLabel("tectonic", "Tectonic (bundled)") },
        { value: "pdflatex", label: engineLabel("pdflatex", "pdflatex (installed TeX)") },
        { value: "xelatex", label: engineLabel("xelatex", "xelatex (installed TeX)") },
        { value: "lualatex", label: engineLabel("lualatex", "lualatex (installed TeX)") },
      ] },
    ],
    buttons: [
      { label: "Import theme…", value: "import", start: true },
      ...(customTheme() ? [{ label: "Remove theme", value: "remove", start: true }] : []),
      { label: "Cancel", value: null },
      { label: "Save", value: "ok", primary: true },
    ],
  });
  if (!r) return;
  if (r.button === "import") return importTheme();
  if (r.button === "remove") return removeTheme();
  const newTheme = r.values.theme;
  const newFont = +r.values.font;
  const newMode = r.values.defaultMode;
  const newAutosave = !!r.values.autosave;
  const newEngine = r.values.latexEngine;
  const engineChanged = newEngine !== (S.config.latex_engine || "auto");
  await invoke("set_settings", {
    theme: newTheme,
    fontSize: newFont,
    defaultEditorMode: newMode,
    autosave: newAutosave,
    latexEngine: newEngine,
  }).catch(() => invoke("set_settings", { theme: newTheme, fontSize: newFont }));

  S.config.theme = newTheme;
  S.config.font_size = newFont;
  S.config.default_editor_mode = newMode;
  S.config.autosave = newAutosave;
  S.config.latex_engine = newEngine;
  if (engineChanged && S.current?.kind === "latex" && !S.dirty) rerenderView();
  document.documentElement.style.setProperty("--editor-font", S.config.font_size + "px");
  applyTheme();
  applyViewerTheme();
}

async function selectTheme(value) {
  await invoke("set_settings", { theme: value });
  S.config.theme = value;
  applyTheme();
  applyViewerTheme();
}

async function importTheme() {
  try {
    const t = await invoke("import_theme");
    if (t) {
      S.config = await invoke("get_config");
      await selectTheme(`custom:${t.id}`);
      toast(`Theme "${t.name}" imported`);
    }
  } catch (e) {
    toast(String(e), "error");
  }
  openSettings();
}

async function removeTheme() {
  const t = customTheme();
  if (t && await confirmBox("Remove theme", `Remove the custom theme "${t.name}"? The JSON file itself is not touched.`, "Remove", true)) {
    await invoke("remove_theme", { id: t.id });
    S.config = await invoke("get_config");
    applyTheme();
    applyViewerTheme();
  }
  openSettings();
}

// ================================================================== chrome: resizer, shortcuts

function bindChrome() {
  bindTree();
  bindTabBar();
  bindOverview();
  bindSearch();
  $("#btn-add-root").onclick = addRoot;
  $("#btn-settings").onclick = openSettings;
  const collapseBtn = $("#btn-collapse-sidebar");
  if (collapseBtn) collapseBtn.onclick = toggleSidebar;

  const rz = $("#resizer");
  rz.addEventListener("pointerdown", (e) => {
    rz.setPointerCapture(e.pointerId);
    document.body.classList.add("resizing");
    const move = (ev) => {
      const w = Math.min(540, Math.max(180, ev.clientX));
      document.documentElement.style.setProperty("--sidebar-w", w + "px");
      S.config.sidebar_width = w;
    };
    rz.addEventListener("pointermove", move);
    rz.addEventListener("pointerup", () => {
      rz.removeEventListener("pointermove", move);
      document.body.classList.remove("resizing");
      invoke("set_settings", { sidebarWidth: S.config.sidebar_width });
    }, { once: true });
  });

  document.addEventListener("mousedown", (e) => {
    if (S.outlineOpen && !e.target.closest("#toc-popover") && !e.target.closest("#tb-outline")) closeOutline();
  });

  document.addEventListener("keydown", (e) => {
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    if (document.querySelector(".modal-backdrop")) return;

    const inEditor = !!e.target.closest?.(".editor, #notes-editor");

    if (mod && k === "k" && !inEditor) { e.preventDefault(); openSearch(); }
    else if (mod && k === "p") { e.preventDefault(); openSearch(); }
    else if (mod && k === "s") { e.preventDefault(); save(); }
    else if (mod && k === "e") { e.preventDefault(); setEdit(!S.edit); }
    else if (mod && k === "f" && S.view?.find) { e.preventDefault(); openFind(); }
    else if (mod && k === "\\") { e.preventDefault(); toggleSidebar(); }
    else if (mod && k === "w" && S.tabs.length) {
      e.preventDefault();
      const idx = S.tabs.findIndex((t) => S.current && !S.current.tag && t.root === S.current.root && t.path === S.current.path);
      if (idx >= 0) closeTab(idx);
    } else if (mod && e.key === "Tab") {
      e.preventDefault();
      cycleTab(e.shiftKey ? -1 : 1);
    } else if (e.altKey && k === "n" && S.current && !S.current.tag && !S.current.isDir) {
      e.preventDefault();
      toggleNotes();
    } else if (e.altKey && e.key === "ArrowLeft") {
      e.preventDefault();
      navHistory(-1);
    } else if (e.altKey && e.key === "ArrowRight") {
      e.preventDefault();
      navHistory(1);
    } else if (mod && k === "n") {
      e.preventDefault();
      const d = dropTarget();
      if (d) newNote(d.root, d.path);
    } else if (e.key === "F2" && S.current && !S.current.tag && S.current.path) {
      e.preventDefault();
      renameEntry(S.current.root, S.current.path);
    } else if (e.key === "Escape") {
      closeSearch();
      if (S.findOpen) closeFind();
      if (S.outlineOpen) closeOutline();
    }
  });

  window.addEventListener("beforeunload", (e) => {
    if (S.dirty || S.notesDirty) { e.preventDefault(); e.returnValue = ""; }
  });
}

init().catch((e) => {
  console.error(e);
  document.body.innerHTML = `<pre style="padding:2rem;color:#c00">NoteDeck failed to start:\n${esc(e?.stack || e)}</pre>`;
});
