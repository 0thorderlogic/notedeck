// Shared helpers: Tauri bridge, escaping, icons, small UI primitives.

export const invoke = (...a) => window.__TAURI__.core.invoke(...a);
export const listen = (...a) => window.__TAURI__.event.listen(...a);

const IS_WINDOWS = navigator.userAgent.includes("Windows");

const NOTEFILE_BASE = IS_WINDOWS ? "http://notefile.localhost/" : "notefile://localhost/";

/** URL served by the Rust `notefile` protocol for a library file. */
export function fileUrl(root, path, query = "") {
  const enc = path.split("/").map(encodeURIComponent).join("/");
  return `${NOTEFILE_BASE}${root}/${enc}${query ? "?" + query : ""}`;
}

/** URL of HTML staged with the `set_preview` command (see protocol.rs). */
export function previewUrl(token, version = 0) {
  return `${NOTEFILE_BASE}__preview/${encodeURIComponent(token)}?v=${version}`;
}

/** Preview bridge as served by the `notefile` protocol, for note documents. */
export const NOTE_BRIDGE_URL = `${NOTEFILE_BASE}__nd/frame-bridge.js`;

/** URL of the folder containing `path` (with trailing slash), for <base href>. */
export function dirUrl(root, path) {
  const dir = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
  return fileUrl(root, dir).replace(/\/?$/, "/");
}

export function esc(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
}

export function h(html) {
  const t = document.createElement("template");
  t.innerHTML = html.trim();
  return t.content.firstElementChild;
}

export function debounce(fn, ms) {
  let t;
  return (...a) => {
    clearTimeout(t);
    t = setTimeout(() => fn(...a), ms);
  };
}

export const baseName = (p) => p.split("/").pop();
export const parentPath = (p) => (p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "");
export const extOf = (p) => (p.includes(".") ? p.split(".").pop().toLowerCase() : "");

export function fmtSize(n) {
  if (!n) return "—";
  const u = ["B", "KB", "MB", "GB"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(i ? 1 : 0)} ${u[i]}`;
}

export function fmtDate(secs) {
  if (!secs) return "—";
  const d = new Date(secs * 1000);
  const today = new Date();
  if (d.toDateString() === today.toDateString()) return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return d.toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" });
}

// ---------------------------------------------------------------- icons (Lucide-style, MIT)
const P = {
  folder: '<path d="M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.7-.9L9.6 3.9A2 2 0 0 0 7.9 3H4a2 2 0 0 0-2 2v13c0 1.1.9 2 2 2Z"/>',
  folderOpen: '<path d="m6 14 1.5-2.9A2 2 0 0 1 9.2 10H20a2 2 0 0 1 1.9 2.5l-1.5 6a2 2 0 0 1-1.9 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.7.9l.8 1.2a2 2 0 0 0 1.7.9H18a2 2 0 0 1 2 2v2"/>',
  file: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>',
  text: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M16 13H8M16 17H8M10 9H8"/>',
  code: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="m10 13-2 2 2 2M14 17l2-2-2-2"/>',
  tex: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M8 12h3M9.5 12v5M12.5 14.5l3 3M15.5 14.5l-3 3"/>',
  md: '<rect x="2" y="5" width="20" height="14" rx="2"/><path d="M6 15V9l2.5 3L11 9v6M15 9v6m0 0-2-2m2 2 2-2"/>',
  pdf: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M8 17v-4h1.2a1.2 1.2 0 0 1 0 2.4H8M13 13v4h.8a2 2 0 0 0 0-4Z"/>',
  sheet: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M3 9h18M3 15h18M9 3v18M15 3v18"/>',
  slides: '<rect x="2" y="3" width="20" height="14" rx="2"/><path d="M8 21h8M12 17v4"/>',
  doc: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="m8 12 1.2 5 1.8-4 1.8 4 1.2-5"/>',
  image: '<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.1-3.1a2 2 0 0 0-2.8 0L6 21"/>',
  star: '<path d="M12 2l3.1 6.3 6.9 1-5 4.9 1.2 6.8L12 17.8 5.8 21l1.2-6.8-5-4.9 6.9-1Z"/>',
  search: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  settings: '<path d="M12.2 2h-.4a2 2 0 0 0-2 2v.2a2 2 0 0 1-1 1.7l-.4.3a2 2 0 0 1-2 0l-.2-.1a2 2 0 0 0-2.7.7l-.2.4a2 2 0 0 0 .7 2.7l.2.1a2 2 0 0 1 1 1.7v.5a2 2 0 0 1-1 1.8l-.2.1a2 2 0 0 0-.7 2.7l.2.4a2 2 0 0 0 2.7.7l.2-.1a2 2 0 0 1 2 0l.4.3a2 2 0 0 1 1 1.7v.2a2 2 0 0 0 2 2h.4a2 2 0 0 0 2-2v-.2a2 2 0 0 1 1-1.7l.4-.3a2 2 0 0 1 2 0l.2.1a2 2 0 0 0 2.7-.7l.2-.4a2 2 0 0 0-.7-2.7l-.2-.1a2 2 0 0 1-1-1.8v-.4a2 2 0 0 1 1-1.8l.2-.1a2 2 0 0 0 .7-2.7l-.2-.4a2 2 0 0 0-2.7-.7l-.2.1a2 2 0 0 1-2 0l-.4-.3a2 2 0 0 1-1-1.7V4a2 2 0 0 0-2-2Z"/><circle cx="12" cy="12" r="3"/>',
  edit: '<path d="M12 20h9"/><path d="M16.4 3.6a2.1 2.1 0 1 1 3 3L7 19l-4 1 1-4Z"/>',
  eye: '<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/>',
  save: '<path d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2Z"/><path d="M17 21v-8H7v8M7 3v5h8"/>',
  external: '<path d="M15 3h6v6M10 14 21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>',
  more: '<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>',
  chevron: '<path d="m9 18 6-6-6-6"/>',
  tag: '<path d="M12.6 2.6A2 2 0 0 0 11.2 2H4a2 2 0 0 0-2 2v7.2a2 2 0 0 0 .6 1.4l8.7 8.7a2.4 2.4 0 0 0 3.4 0l6.6-6.6a2.4 2.4 0 0 0 0-3.4Z"/><circle cx="7.5" cy="7.5" r=".5"/>',
  trash: '<path d="M3 6h18M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>',
  x: '<path d="M18 6 6 18M6 6l12 12"/>',
  refresh: '<path d="M3 12a9 9 0 0 1 9-9 9.8 9.8 0 0 1 6.7 2.7L21 8M21 3v5h-5M21 12a9 9 0 0 1-9 9 9.8 9.8 0 0 1-6.7-2.7L3 16M8 16H3v5"/>',
  import: '<path d="M12 3v12M8 11l4 4 4-4"/><path d="M8 5H4a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2h-4"/>',
  library: '<path d="m16 6 4 14M12 6v14M8 8v12M4 4v16"/>',
  clock: '<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>',
  zoomIn: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3M11 8v6M8 11h6"/>',
  zoomOut: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3M8 11h6"/>',
  expand: '<path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7"/>',
  bold: '<path d="M6 12h9a4 4 0 0 1 0 8H6V4h8a4 4 0 0 1 0 8"/>',
  italic: '<path d="M19 4h-9M14 20H5M15 4 9 20"/>',
  heading: '<path d="M6 12h12M6 20V4M18 20V4"/>',
  link: '<path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7"/>',
  list: '<path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01"/>',
  check: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="m9 12 2 2 4-4"/>',
  quote: '<path d="M3 21c3 0 7-1 7-8V5c0-1.3-.8-2-2-2H4c-1.3 0-2 .8-2 2v6c0 1.2.8 2 2 2h3c0 4-3 6-4 6Zm12 0c3 0 7-1 7-8V5c0-1.3-.8-2-2-2h-4c-1.3 0-2 .8-2 2v6c0 1.2.8 2 2 2h3c0 4-3 6-4 6Z"/>',
  split: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M12 3v18"/>',
  arrowLeft: '<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>',
  arrowRight: '<path d="M5 12h14"/><path d="m12 5 7 7-7 7"/>',
  panelLeft: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M9 3v18"/>',
  panelRight: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M15 3v18"/>',
  note: '<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"/><path d="M14 2v6h6"/><path d="M8 13h8M8 17h5"/>',
  outline: '<path d="M3 6h18M7 12h14M7 18h10"/>',
  chevronUp: '<path d="m18 15-6-6-6 6"/>',
  chevronDown: '<path d="m6 9 6 6 6-6"/>',
  sync: '<path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16"/><path d="M16 16h5v5"/>',
  sortAsc: '<path d="m18 15-6-6-6 6"/>',
  sortDesc: '<path d="m6 9 6 6 6-6"/>',
};

// Colours a custom theme passes into Markdown preview frames (null = built-in palette).
let previewVarsValue = null;
export const previewVars = () => previewVarsValue;
export function setPreviewVars(v) { previewVarsValue = v; }

export function icon(name, cls = "") {
  return `<svg class="ic ${cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${P[name] || P.file}</svg>`;
}

export function kindIcon(kind, open = false) {
  return icon(
    { folder: open ? "folderOpen" : "folder", html: "code", markdown: "md", pdf: "pdf", latex: "tex", docx: "doc", sheet: "sheet", pptx: "slides", office: "doc", image: "image", text: "text" }[kind] || "file",
    `k-${kind}`
  );
}

// ---------------------------------------------------------------- toast
let toastTimer;
export function toast(msg, type = "info") {
  const el = document.getElementById("toast");
  el.textContent = msg;
  el.className = `show ${type}`;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (el.className = ""), type === "error" ? 5000 : 2600);
}

// ---------------------------------------------------------------- modal dialogs
/**
 * Generic modal. `fields`: [{name, label, value, type:'text'|'select', options}]
 * `buttons`: [{label, value, primary, danger}]. Resolves to {button, values} or null.
 */
export function modal({ title, message = "", fields = [], buttons = [{ label: "Cancel", value: null }, { label: "OK", value: "ok", primary: true }] }) {
  return new Promise((resolve) => {
    const root = document.getElementById("modal-root");
    const el = h(`<div class="modal-backdrop"><form class="modal">
      <h2>${esc(title)}</h2>
      ${message ? `<p class="modal-msg">${message}</p>` : ""}
      ${fields
        .map((f) => {
          if (f.type === "select") {
            return `<label>${esc(f.label)}<select name="${f.name}">${f.options.map((o) => `<option value="${esc(o.value)}" ${o.value === f.value ? "selected" : ""}>${esc(o.label)}</option>`).join("")}</select></label>`;
          }
          if (f.type === "checkbox") {
            return `<label class="check-row"><input type="checkbox" name="${f.name}" ${f.value ? "checked" : ""}><span>${esc(f.label)}</span></label>`;
          }
          return `<label>${esc(f.label)}<input name="${f.name}" value="${esc(f.value ?? "")}" autocomplete="off" spellcheck="false"></label>`;
        })
        .join("")}
      <div class="modal-actions">${buttons
        .map((b, i) => `<button type="${b.primary ? "submit" : "button"}" data-i="${i}" class="btn ${b.primary ? "primary" : ""} ${b.danger ? "danger" : ""} ${b.start ? "start" : ""}">${esc(b.label)}</button>`)
        .join("")}</div>
    </form></div>`);
    const form = el.querySelector("form");
    const finish = (b) => {
      const values = Object.fromEntries(new FormData(form).entries());
      for (const f of fields) {
        if (f.type === "checkbox") values[f.name] = !!form.elements[f.name]?.checked;
      }
      el.remove();
      document.removeEventListener("keydown", onKey, true);
      resolve(b == null || b.value == null ? null : { button: b.value, values });
    };
    const onKey = (e) => {
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); finish(null); }
    };
    document.addEventListener("keydown", onKey, true);
    form.addEventListener("submit", (e) => { e.preventDefault(); finish(buttons.find((b) => b.primary)); });
    el.querySelectorAll("button[type=button]").forEach((btn) => btn.addEventListener("click", () => finish(buttons[+btn.dataset.i])));
    el.addEventListener("mousedown", (e) => { if (e.target === el) finish(null); });
    root.appendChild(el);
    const first = form.querySelector('input:not([type="checkbox"])');
    if (first) {
      first.focus();
      // Select the name part without the extension.
      const v = first.value, dot = v.lastIndexOf(".");
      first.setSelectionRange(0, dot > 0 ? dot : v.length);
    } else form.querySelector(".primary")?.focus();
  });
}

export async function promptText(title, label, value = "") {
  const r = await modal({ title, fields: [{ name: "v", label, value }] });
  return r ? r.values.v.trim() : null;
}

export async function confirmBox(title, message, okLabel = "OK", danger = false) {
  const r = await modal({ title, message: esc(message), buttons: [{ label: "Cancel", value: null }, { label: okLabel, value: "ok", primary: true, danger }] });
  return !!r;
}

// ---------------------------------------------------------------- context menu
export function contextMenu(x, y, items) {
  closeMenu();
  const el = h(`<div class="ctx-menu" id="ctx-menu"></div>`);
  for (const it of items) {
    if (it === "-") { el.appendChild(h(`<div class="ctx-sep"></div>`)); continue; }
    const b = h(`<button class="ctx-item ${it.danger ? "danger" : ""}">${it.icon ? icon(it.icon) : '<span class="ic"></span>'}<span>${esc(it.label)}</span>${it.hint ? `<kbd>${esc(it.hint)}</kbd>` : ""}</button>`);
    b.addEventListener("click", () => { closeMenu(); it.action(); });
    el.appendChild(b);
  }
  document.body.appendChild(el);
  const r = el.getBoundingClientRect();
  el.style.left = Math.min(x, innerWidth - r.width - 6) + "px";
  el.style.top = Math.min(y, innerHeight - r.height - 6) + "px";
  setTimeout(() => document.addEventListener("mousedown", onDocDown, true));
}
function onDocDown(e) {
  if (!e.target.closest("#ctx-menu")) closeMenu();
}
export function closeMenu() {
  document.getElementById("ctx-menu")?.remove();
  document.removeEventListener("mousedown", onDocDown, true);
}
