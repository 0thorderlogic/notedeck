// NoteDeck UI controller: sidebar, folder tree, toolbar, search, organize actions.

import {
  invoke, listen, esc, h, icon, kindIcon, debounce, toast, modal, promptText, confirmBox,
  contextMenu, baseName, parentPath, fmtSize, fmtDate,
} from "./util.js";
import { openViewer, EDITABLE } from "./viewers.js";

const $ = (s, el = document) => el.querySelector(s);

// Surface UI errors on the app's stdout (helps when debugging).
const logErr = (msg) => invoke("debug_log", { msg }).catch(() => {});
window.addEventListener("error", (e) => logErr(`ERROR ${e.message} @ ${e.filename}:${e.lineno}`));
window.addEventListener("unhandledrejection", (e) => logErr(`REJECTION ${e.reason?.stack || e.reason}`));

const S = {
  config: null,
  trees: new Map(), // root id -> nodes
  expanded: new Set(JSON.parse(localStorage.getItem("expanded") || "[]")),
  collapsedRoots: new Set(JSON.parse(localStorage.getItem("collapsedRoots") || "[]")),
  current: null, // { root, path, kind, isDir } | { tag }
  view: null, // controller returned by the viewer
  edit: false,
  dirty: false,
  overview: { favorites: [], recent: [], tags: [] },
  justDragged: false,
};

const KIND_LABEL = { folder: "Folder", html: "HTML", markdown: "Markdown", pdf: "PDF", docx: "Word", sheet: "Spreadsheet", pptx: "PowerPoint", office: "Document", image: "Image", text: "Text", other: "File" };

// ================================================================== init

async function init() {
  S.config = await invoke("get_config");
  applyTheme();
  document.documentElement.style.setProperty("--sidebar-w", S.config.sidebar_width + "px");
  document.documentElement.style.setProperty("--editor-font", S.config.font_size + "px");
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => { if (S.config.theme === "system") { applyTheme(); rerenderView(); } });

  bindChrome();
  await refreshAll();

  listen("library-changed", (e) => onLibraryChanged(e.payload));
  listen("index-done", () => { if ($("#search-overlay").classList.contains("open")) runSearch(); });
  bindOsDrop();

  const last = JSON.parse(localStorage.getItem("last") || "null");
  const node = last && findNode(last.root, last.path);
  if (node) openEntry(last.root, last.path, { kind: node.kind, isDir: node.is_dir });
  else showHome();
}

function applyTheme() {
  const t = S.config.theme === "system" ? (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light") : S.config.theme;
  document.documentElement.dataset.theme = t;
}
const theme = () => document.documentElement.dataset.theme;

async function refreshAll() {
  S.config = await invoke("get_config");
  await Promise.all(S.config.roots.map((r) => loadTree(r.id)));
  await loadOverview();
  renderTrees();
}

async function loadTree(root) {
  try { S.trees.set(root, await invoke("list_tree", { root })); } catch (e) { S.trees.set(root, []); }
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

// ================================================================== tree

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

const key = (root, path) => `${root}:${path}`;
function saveExpanded() {
  localStorage.setItem("expanded", JSON.stringify([...S.expanded]));
  localStorage.setItem("collapsedRoots", JSON.stringify([...S.collapsedRoots]));
}

function renderTrees() {
  const el = $("#trees");
  if (!S.config.roots.length) {
    el.innerHTML = `<div class="side-empty">No library yet.<br><button class="btn small primary" id="side-add-root">${icon("plus")} Add a folder</button></div>`;
    $("#side-add-root").onclick = addRoot;
    return;
  }
  const cur = S.current && !S.current.tag ? key(S.current.root, S.current.path) : "";
  const rows = (root, nodes, depth) =>
    nodes
      .map((n) => {
        const k = key(root, n.path);
        const open = n.is_dir && S.expanded.has(k);
        return `<li>
          <div class="row ${k === cur ? "active" : ""}" data-root="${root}" data-path="${esc(n.path)}" data-dir="${n.is_dir ? 1 : 0}" data-kind="${n.kind}" style="--depth:${depth}" title="${esc(n.name)}">
            <span class="twisty ${n.is_dir ? (open ? "open" : "") : "none"}">${n.is_dir ? icon("chevron") : ""}</span>
            ${kindIcon(n.kind, open)}<span class="label">${esc(n.name)}</span>
          </div>
          ${open && n.children?.length ? `<ul>${rows(root, n.children, depth + 1)}</ul>` : ""}
        </li>`;
      })
      .join("");
  el.innerHTML = S.config.roots
    .map((r) => {
      const nodes = S.trees.get(r.id) || [];
      const open = !S.collapsedRoots.has(r.id);
      return `<div class="tree-root">
        <div class="row root-row ${key(r.id, "") === cur ? "active" : ""}" data-root="${r.id}" data-path="" data-dir="1" data-kind="folder" title="${esc(r.path)}">
          <span class="twisty ${open ? "open" : ""}">${icon("chevron")}</span>${icon("library")}<span class="label">${esc(r.name)}</span><span class="count">${countFiles(nodes)}</span>
        </div>
        ${open ? `<ul>${rows(r.id, nodes, 1)}</ul>` : ""}
      </div>`;
    })
    .join("");
}

function revealInTree(root, path) {
  S.collapsedRoots.delete(root);
  const parts = path.split("/");
  for (let i = 1; i < parts.length; i++) S.expanded.add(key(root, parts.slice(0, i).join("/")));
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
  renderTrees();
}

function rowTarget(row) {
  return { root: +row.dataset.root, path: row.dataset.path, isDir: row.dataset.dir === "1", kind: row.dataset.kind };
}

function bindTree() {
  const el = $("#trees");
  el.addEventListener("click", (e) => {
    if (S.justDragged) return;
    const row = e.target.closest(".row");
    if (!row) return;
    const t = rowTarget(row);
    if (t.isDir && e.target.closest(".twisty")) return toggleFolder(t.root, t.path);
    if (t.isDir) {
      const k = key(t.root, t.path);
      const isCurrent = S.current && !S.current.tag && key(S.current.root, S.current.path) === k;
      // First click opens the folder; clicking the open folder again toggles it.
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
  enableDragMove(el);
}

// ================================================================== drag to move (pointer-based: works with OS drop enabled on every platform)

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
      const ok = el && +el.dataset.root === src.root && el.dataset.path !== src.path && !el.dataset.path.startsWith(src.path + "/") && el.dataset.path !== parentPath(src.path);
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
        await moveEntry(src.root, src.path, target.dataset.path);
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
      if (p.type === "enter") { const d = dropTarget(); overlay.querySelector("b").textContent = d ? `${rootName(d.root)}${d.path ? " / " + d.path : ""}` : "a new library"; }
      overlay.classList.add("show");
    } else if (p.type === "leave") overlay.classList.remove("show");
    else if (p.type === "drop") {
      overlay.classList.remove("show");
      const d = dropTarget();
      if (!d) {
        // No library yet: a dropped folder becomes the library.
        if (p.paths.length === 1) {
          try { const r = await invoke("add_root", { path: p.paths[0] }); await refreshAll(); openEntry(r.id, "", { isDir: true, kind: "folder" }); } catch (e) { toast(String(e), "error"); }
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
    revealInTree(root, dir + "/x");
    renderTrees();
    if (S.current?.isDir && S.current.root === root && S.current.path === dir) renderFolder();
    toast(`Imported ${added.length} item${added.length === 1 ? "" : "s"} into ${dir || rootName(root)}`);
  } catch (e) { toast(String(e), "error"); }
}

// ================================================================== sidebar overview (favorites, recent, tags)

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
  const dl = $("#tag-options");
  dl.innerHTML = tags.map(([t]) => `<option value="${esc(t)}">`).join("");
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

// ================================================================== opening things

async function confirmLeave() {
  if (!S.dirty) return true;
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
  try { S.view?.destroy?.(); } catch { /* ignore */ }
  S.view = null;
}

async function openEntry(root, path, { kind, isDir, edit = false } = {}) {
  if (!(await confirmLeave())) return;
  const node = findNode(root, path);
  if (!node) return showHome();
  destroyView();
  S.current = { root, path, kind: node.kind, isDir: node.is_dir, modified: node.modified };
  S.edit = edit && EDITABLE.has(node.kind);
  setDirty(false);
  localStorage.setItem("last", JSON.stringify({ root, path }));
  renderTrees();
  renderOverview();
  if (node.is_dir) return renderFolder();
  await renderFile();
  invoke("touch_recent", { root, path }).then(loadOverview).catch(() => {});
}

function setDirty(d) {
  S.dirty = d;
  document.body.classList.toggle("dirty", d);
  const b = $("#tb-save");
  if (b) b.disabled = !d;
  document.title = (d ? "● " : "") + (S.current?.path ? baseName(S.current.path) + " — " : "") + "NoteDeck";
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
  const tb = $("#toolbar");
  tb.replaceChildren(...children.filter(Boolean));
}

function setStatus(text) {
  $("#statusbar .status-text").textContent = text || "";
}

// ------------------------------------------------------------------ file view

async function renderFile() {
  const c = S.current;
  const node = findNode(c.root, c.path);
  const meta = await invoke("get_meta", { root: c.root, path: c.path }).catch(() => ({ tags: [], favorite: false }));
  const editable = EDITABLE.has(c.kind);

  const actions = h(`<div class="tb-actions">
    <div class="tags-edit">${meta.tags.map((t) => `<span class="tag chip">#${esc(t)}<button data-rm="${esc(t)}" title="Remove tag">${icon("x")}</button></span>`).join("")}
      <input class="tag-input" list="tag-options" placeholder="+ tag" spellcheck="false"></div>
    <button class="icon-btn ${meta.favorite ? "fav-on" : ""}" id="tb-fav" title="Favorite">${icon("star")}</button>
    ${editable ? `<div class="seg">
        <button class="seg-btn ${S.edit ? "" : "active"}" id="tb-view" title="Preview (Ctrl+E)">${icon("eye")}<span>View</span></button>
        <button class="seg-btn ${S.edit ? "active" : ""}" id="tb-edit" title="Edit (Ctrl+E)">${icon("edit")}<span>Edit</span></button>
      </div>
      <button class="btn primary small" id="tb-save" title="Save (Ctrl+S)" ${S.dirty ? "" : "disabled"} ${S.edit ? "" : "hidden"}>${icon("save")}<span>Save</span></button>` : ""}
    <button class="icon-btn" id="tb-ext" title="Open with default app">${icon("external")}</button>
    <button class="icon-btn" id="tb-more" title="More">${icon("more")}</button>
  </div>`);
  setToolbar(breadcrumb(c.root, c.path), actions);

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
    $("#tb-fav").classList.toggle("fav-on", on);
    loadOverview();
  };
  if (editable) {
    $("#tb-view", actions).onclick = () => setEdit(false);
    $("#tb-edit", actions).onclick = () => setEdit(true);
    $("#tb-save", actions).onclick = save;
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
  const ctx = { root: c.root, path: c.path, kind: c.kind, el, theme: theme(), edit: S.edit, onDirty: setDirty, setStatus: (t) => setStatus(t) };
  try {
    const ctrl = await openViewer(ctx);
    if (S.current !== c) { ctrl?.destroy?.(); return; }
    S.view = ctrl;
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

async function save() {
  if (!S.view?.save || !S.dirty) return true;
  try {
    const r = await S.view.save();
    if (r === false) return false;
    const n = findNode(S.current.root, S.current.path);
    toast("Saved");
    if (n) S.current.modified = n.modified;
    return true;
  } catch (e) {
    toast("Save failed: " + e, "error");
    return false;
  }
}

function showMissing() {
  destroyView();
  setToolbar(h(`<div class="breadcrumb"><span class="crumb current">${esc(baseName(S.current.path))}</span></div>`));
  $("#viewer").replaceChildren(h(`<div class="empty-state"><h2>This file was moved or deleted</h2><p class="muted">It no longer exists in the library.</p></div>`));
  S.current = null;
  setStatus("");
}

// ------------------------------------------------------------------ folder view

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
  setToolbar(breadcrumb(c.root, c.path), actions);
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

function fileList(entries, title, subtitle = "") {
  const wrap = h(`<div class="folder-view">
    <h1>${esc(title)}</h1>${subtitle ? `<p class="muted">${subtitle}</p>` : ""}
    <div class="file-list">
      <div class="fl-head"><span>Name</span><span>Type</span><span>Size</span><span>Modified</span></div>
      ${entries
        .map(
          (n) => `<div class="fl-row" data-root="${n.root}" data-path="${esc(n.path)}" data-dir="${n.is_dir || n.kind === "folder" ? 1 : 0}" data-kind="${n.kind}">
            <span class="fl-name">${kindIcon(n.kind)}<span>${esc(n.name)}</span>${n.showPath ? `<small class="muted">${esc(rootName(n.root))} / ${esc(parentPath(n.path))}</small>` : ""}</span>
            <span class="muted">${KIND_LABEL[n.kind] || "File"}</span>
            <span class="muted">${n.is_dir ? countFiles(n.children) + " items" : fmtSize(n.size)}</span>
            <span class="muted">${fmtDate(n.modified)}</span>
          </div>`
        )
        .join("")}
    </div></div>`);
  const list = $(".file-list", wrap);
  list.addEventListener("click", (e) => {
    if (S.justDragged) return;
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
  return wrap;
}

async function openTag(tag) {
  if (!(await confirmLeave())) return;
  destroyView();
  S.current = { tag };
  setDirty(false);
  renderTrees();
  renderOverview();
  const entries = await invoke("files_with_tag", { tag });
  const rows = entries.map((e) => {
    const n = findNode(e.root, e.path) || {};
    return { ...n, ...e, is_dir: e.kind === "folder", showPath: true };
  });
  setToolbar(h(`<nav class="breadcrumb"><span class="crumb current">${icon("tag")}#${esc(tag)}</span></nav>`));
  $("#viewer").className = "viewer kind-folder";
  $("#viewer").replaceChildren(fileList(rows, `#${tag}`, `${rows.length} item${rows.length === 1 ? "" : "s"} tagged`));
  setStatus("");
}

function showHome() {
  destroyView();
  S.current = null;
  setDirty(false);
  renderTrees();
  setToolbar(h(`<nav class="breadcrumb"><span class="crumb current">NoteDeck</span></nav>`));
  const v = $("#viewer");
  v.className = "viewer";
  if (!S.config.roots.length) {
    v.replaceChildren(h(`<div class="empty-state welcome">
      <img src="icon.png" class="welcome-logo" alt="">
      <h1>Welcome to NoteDeck</h1>
      <p class="muted">Pick the folder where you keep your notes. Its subfolders become your categories, and NoteDeck shows HTML, Markdown, PDF, Word, Excel and PowerPoint files inside the app.</p>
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
  if (S.current?.root === id) S.current = null;
  await refreshAll();
  showHome();
}

async function newNote(root, parent) {
  const r = await modal({
    title: "New note",
    fields: [
      { name: "name", label: "Name", value: "Untitled" },
      { name: "kind", label: "Type", type: "select", value: localStorage.getItem("noteKind") || "md", options: [{ value: "md", label: "Markdown (.md)" }, { value: "html", label: "HTML page (.html)" }, { value: "txt", label: "Plain text (.txt)" }] },
    ],
    buttons: [{ label: "Cancel", value: null }, { label: "Create", value: "ok", primary: true }],
  });
  if (!r || !r.values.name.trim()) return;
  localStorage.setItem("noteKind", r.values.kind);
  try {
    const path = await invoke("create_note", { root, parent, name: r.values.name, kind: r.values.kind });
    await loadTree(root);
    revealInTree(root, path);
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

/** Keep the open item pointing at the right place after a rename/move. */
function remapCurrent(root, oldPath, newPath) {
  const c = S.current;
  if (!c || c.tag || c.root !== root) return false;
  if (c.path === oldPath) c.path = newPath;
  else if (c.path.startsWith(oldPath + "/")) c.path = newPath + c.path.slice(oldPath.length);
  else return false;
  localStorage.setItem("last", JSON.stringify({ root, path: c.path }));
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
  try {
    const np = await invoke("rename_entry", { root, path, newName: name });
    remapExpanded(root, path, np);
    const moved = remapCurrent(root, path, np);
    await loadTree(root);
    renderTrees();
    loadOverview();
    if (moved) {
      const n = findNode(root, S.current.path);
      if (n) { S.current.kind = n.kind; }
      S.current.isDir ? renderFolder() : renderToolbarOnly();
    }
  } catch (e) { toast(String(e), "error"); }
}

async function moveEntry(root, path, destDir) {
  try {
    const np = await invoke("move_entry", { root, path, destDir });
    remapExpanded(root, path, np);
    const moved = remapCurrent(root, path, np);
    S.expanded.add(key(root, destDir));
    revealInTree(root, np);
    await loadTree(root);
    renderTrees();
    loadOverview();
    if (moved) S.current.isDir ? renderFolder() : renderToolbarOnly();
    else if (S.current?.isDir && S.current.root === root) renderFolder();
    toast(`Moved to ${destDir || rootName(root)}`);
  } catch (e) { toast(String(e), "error"); }
}

async function trashEntry(root, path, isDir) {
  const ok = await confirmBox("Move to trash?", `“${baseName(path)}”${isDir ? " and everything inside it" : ""} will be moved to the system trash. You can restore it from there.`, "Move to trash", true);
  if (!ok) return;
  try {
    await invoke("trash_entry", { root, path });
    const c = S.current;
    const affected = c && !c.tag && c.root === root && (c.path === path || c.path.startsWith(path + "/"));
    if (affected) { S.dirty = false; S.current = null; }
    await loadTree(root);
    renderTrees();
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

function nameMatches(q) {
  const terms = q.toLowerCase().split(/\s+/).filter(Boolean);
  const out = [];
  const walk = (root, nodes) => {
    for (const n of nodes) {
      const hay = n.path.toLowerCase();
      if (terms.every((t) => hay.includes(t))) out.push({ root, path: n.path, name: n.name, kind: n.kind, isDir: n.is_dir });
      if (n.children) walk(root, n.children);
    }
  };
  for (const [root, nodes] of S.trees) walk(root, nodes);
  // Shorter names first: closer matches.
  return out.sort((a, b) => a.name.length - b.name.length).slice(0, 8);
}

const runSearch = debounce(async () => {
  const q = $("#search-input").value.trim();
  const list = $("#search-results");
  if (!q) {
    searchResults = S.overview.recent.map((e) => ({ ...e, isDir: e.kind === "folder", section: "Recent" }));
  } else {
    const names = nameMatches(q).map((r) => ({ ...r, section: "Files & folders" }));
    let hits = [];
    try { hits = await invoke("search", { query: q }); } catch { /* ignore */ }
    const seen = new Set(names.map((n) => key(n.root, n.path)));
    const content = hits
      .filter((hh) => !seen.has(key(hh.root, hh.path)))
      .map((hh) => ({ ...hh, kind: findNode(hh.root, hh.path)?.kind || "file", isDir: false, section: "In notes" }));
    // Name matches that also matched content get their snippet.
    for (const n of names) { const m = hits.find((hh) => hh.root === n.root && hh.path === n.path); if (m) n.snippet = m.snippet; }
    searchResults = [...names, ...content];
  }
  searchSel = 0;
  let lastSection = "";
  list.innerHTML = searchResults.length
    ? searchResults
        .map((r, i) => {
          const sec = r.section !== lastSection ? `<div class="sr-section">${r.section}</div>` : "";
          lastSection = r.section;
          return `${sec}<div class="sr ${i === 0 ? "sel" : ""}" data-i="${i}">
            ${kindIcon(r.kind)}<div class="sr-body"><div class="sr-name">${esc(r.name)} <span class="sr-path">${esc(rootName(r.root))}${r.path.includes("/") ? " / " + esc(parentPath(r.path)) : ""}</span></div>
            ${r.snippet ? `<div class="sr-snip">${r.snippet}</div>` : ""}</div></div>`;
        })
        .join("")
    : `<div class="sr-empty">${q ? "No results." : "Type to search names and the text inside your notes."}</div>`;
}, 120);

function pickSearch(i) {
  const r = searchResults[i];
  if (!r) return;
  closeSearch();
  revealInTree(r.root, r.path);
  openEntry(r.root, r.path, { isDir: r.isDir, kind: r.kind });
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
  const r = await modal({
    title: "Settings",
    message: `Libraries: ${S.config.roots.map((r) => `<b>${esc(r.name)}</b> <span class="muted">${esc(r.path)}</span>`).join("<br>") || "none"}<br><span class="muted small">Right-click a library in the sidebar to rename or remove it.</span>`,
    fields: [
      { name: "theme", label: "Theme", type: "select", value: S.config.theme, options: [{ value: "system", label: "Follow system" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" }] },
      { name: "font", label: "Editor font size", type: "select", value: String(S.config.font_size), options: [12, 13, 14, 15, 16, 18, 20, 22].map((n) => ({ value: String(n), label: n + " px" })) },
    ],
    buttons: [{ label: "Cancel", value: null }, { label: "Save", value: "ok", primary: true }],
  });
  if (!r) return;
  await invoke("set_settings", { theme: r.values.theme, fontSize: +r.values.font });
  S.config.theme = r.values.theme;
  S.config.font_size = +r.values.font;
  document.documentElement.style.setProperty("--editor-font", S.config.font_size + "px");
  applyTheme();
  if (!S.edit) rerenderView();
}

// ================================================================== chrome: resizer, shortcuts

function bindChrome() {
  bindTree();
  bindOverview();
  bindSearch();
  $("#btn-add-root").onclick = addRoot;
  $("#btn-settings").onclick = openSettings;

  const rz = $("#resizer");
  rz.addEventListener("pointerdown", (e) => {
    rz.setPointerCapture(e.pointerId);
    document.body.classList.add("resizing");
    const move = (ev) => {
      const w = Math.min(600, Math.max(180, ev.clientX));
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

  document.addEventListener("keydown", (e) => {
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    if (document.querySelector(".modal-backdrop")) return;
    if (mod && k === "k" && !e.target.closest?.(".editor")) { e.preventDefault(); openSearch(); }
    else if (mod && k === "p") { e.preventDefault(); openSearch(); }
    else if (mod && k === "s") { e.preventDefault(); save(); }
    else if (mod && k === "e") { e.preventDefault(); setEdit(!S.edit); }
    else if (mod && k === "f" && S.view?.find) { e.preventDefault(); S.view.find(); }
    else if (mod && k === "n") {
      e.preventDefault();
      const d = dropTarget();
      if (d) newNote(d.root, d.path);
    } else if (e.key === "F2" && S.current && !S.current.tag && S.current.path) { e.preventDefault(); renameEntry(S.current.root, S.current.path); }
    else if (e.key === "Escape") { closeSearch(); }
  });

  window.addEventListener("beforeunload", (e) => { if (S.dirty) { e.preventDefault(); e.returnValue = ""; } });
}

// Handle for scripted UI tests (see NOTEDECK_EVAL_FILE in main.rs).
window.__nd = { S, openEntry, setEdit, save, openSearch, revealInTree, logErr };

init().catch((e) => {
  console.error(e);
  document.body.innerHTML = `<pre style="padding:2rem;color:#c00">NoteDeck failed to start:\n${esc(e?.stack || e)}</pre>`;
});
