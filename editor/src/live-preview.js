/**
 * Live-preview Markdown decorations for CodeMirror 6.
 *
 * Byte-for-byte lossless: raw Markdown text is always the sole source of truth.
 * Decorations only style/render lines & blocks outside the active cursor range;
 * moving the cursor into a line or block reveals its raw Markdown syntax.
 */

import { StateField, StateEffect } from '@codemirror/state';
import { Decoration, EditorView, ViewPlugin, WidgetType } from '@codemirror/view';
import { syntaxTree } from '@codemirror/language';

export const setLivePreviewModeEffect = StateEffect.define();

const CALLOUT_TYPES = new Set(['NOTE', 'TIP', 'WARNING', 'IMPORTANT', 'CAUTION']);
const CALLOUT_LABELS = {
  NOTE: 'Note',
  TIP: 'Tip',
  WARNING: 'Warning',
  IMPORTANT: 'Important',
  CAUTION: 'Caution',
};
const CALLOUT_ICONS = {
  NOTE: 'i',
  TIP: '✦',
  WARNING: '!',
  IMPORTANT: '◆',
  CAUTION: '⚠',
};

const HEADING_RE = /^(#{1,6})(\s+)/;
const TASK_RE = /^(\s*(?:[-*+]|\d+[.)])\s+)\[([ xX])\](\s?)/;
const CALLOUT_HEAD_RE = /^(\s*>\s*)\[!(NOTE|TIP|WARNING|IMPORTANT|CAUTION)\]([^\n]*)$/i;
const HR_RE = /^\s*(?:-\s*-\s*-[-\s]*|\*\s*\*\s*\*[\*\s]*|_\s*_\s*_[_\s]*)$/;
const TABLE_SEP_RE = /^\s*\|?\s*:?-{3,}:?\s*(?:\|\s*:?-{3,}:?\s*)+\|?\s*$/;
const WIKILINK_RE = /(!?)\[\[([^\]|\n]+)(?:\|([^\]\n]*))?\]\]/g;
const INLINE_MATH_RE = /(?<!\\)\$(?!\s)((?:\\\$|[^$\n])+?)(?<!\s)(?<!\\)\$/g;

function selectionTouches(state, from, to) {
  for (const range of state.selection.ranges) {
    if (range.from <= to && range.to >= from) {
      return true;
    }
  }
  return false;
}

function escapeHtml(str) {
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function renderInlineSimple(text) {
  // Lightweight safe HTML preview for table cells and <details> content.
  let out = escapeHtml(text);
  out = out.replace(/`([^`]+)`/g, '<code class="nd-inline-code">$1</code>');
  out = out.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
  out = out.replace(/~~([^~]+)~~/g, '<del>$1</del>');
  out = out.replace(/(?<!\*)\*([^*\n]+)\*(?!\*)/g, '<em>$1</em>');
  out = out.replace(
    /(!?)\[\[([^\]|]+)(?:\|([^\]]+))?\]\]/g,
    (_m, bang, target, alias) => {
      const label = alias || target;
      const cls = bang ? 'nd-embed-pill' : 'nd-wikilink';
      return `<span class="${cls}" data-wikilink="${target.trim()}">${label}</span>`;
    }
  );
  return out;
}

function renderKatexToElement(container, expr, displayMode) {
  const katex = typeof window !== 'undefined' ? window.katex : null;
  if (katex && typeof katex.renderToString === 'function') {
    try {
      container.innerHTML = katex.renderToString(expr, {
        displayMode,
        throwOnError: false,
        strict: false,
      });
      container.classList.add('nd-math-rendered');
      return;
    } catch (_err) {
      // Fall through to graceful fallback text.
    }
  }
  container.classList.add('nd-math-fallback');
  container.textContent = displayMode ? `$$\n${expr}\n$$` : `$${expr}$`;
}

// ---------------------------------------------------------------------------
// Widgets
// ---------------------------------------------------------------------------

class TaskCheckboxWidget extends WidgetType {
  constructor(checked, bracketFrom) {
    super();
    this.checked = checked;
    this.bracketFrom = bracketFrom;
  }

  eq(other) {
    return other.checked === this.checked && other.bracketFrom === this.bracketFrom;
  }

  toDOM(view) {
    const input = document.createElement('input');
    input.type = 'checkbox';
    input.className = 'nd-task-checkbox';
    input.checked = this.checked;
    input.setAttribute('aria-label', this.checked ? 'Mark task incomplete' : 'Mark task complete');
    input.addEventListener('mousedown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      const next = this.checked ? ' ' : 'x';
      view.dispatch({
        changes: { from: this.bracketFrom + 1, to: this.bracketFrom + 2, insert: next },
      });
    });
    return input;
  }

  ignoreEvent() {
    return true;
  }
}

class CalloutBadgeWidget extends WidgetType {
  constructor(type, extraTitle) {
    super();
    this.type = type;
    this.extraTitle = extraTitle;
  }

  eq(other) {
    return other.type === this.type && other.extraTitle === this.extraTitle;
  }

  toDOM() {
    const wrap = document.createElement('span');
    wrap.className = `nd-callout-badge nd-callout-badge-${this.type.toLowerCase()}`;

    const icon = document.createElement('span');
    icon.className = 'nd-callout-icon';
    icon.textContent = CALLOUT_ICONS[this.type] || 'i';
    wrap.appendChild(icon);

    const label = document.createElement('span');
    label.className = 'nd-callout-title';
    label.textContent = this.extraTitle.trim() || CALLOUT_LABELS[this.type] || this.type;
    wrap.appendChild(label);

    return wrap;
  }

  ignoreEvent() {
    return false;
  }
}

class MathWidget extends WidgetType {
  constructor(expr, displayMode, sourceFrom) {
    super();
    this.expr = expr;
    this.displayMode = displayMode;
    this.sourceFrom = sourceFrom;
  }

  eq(other) {
    return (
      other.expr === this.expr &&
      other.displayMode === this.displayMode &&
      other.sourceFrom === this.sourceFrom
    );
  }

  toDOM(view) {
    const el = document.createElement(this.displayMode ? 'div' : 'span');
    el.className = this.displayMode ? 'nd-math-block' : 'nd-math-inline';
    el.title = 'Click to edit LaTeX';
    renderKatexToElement(el, this.expr, this.displayMode);
    el.addEventListener('mousedown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      view.dispatch({
        selection: { anchor: this.sourceFrom },
        scrollIntoView: true,
      });
      view.focus();
    });
    return el;
  }

  ignoreEvent() {
    return true;
  }
}

class TableWidget extends WidgetType {
  constructor(headers, rows, alignments, sourceFrom, rowLineStarts) {
    super();
    this.headers = headers;
    this.rows = rows;
    this.alignments = alignments;
    this.sourceFrom = sourceFrom;
    this.rowLineStarts = rowLineStarts;
  }

  eq(other) {
    return (
      other.sourceFrom === this.sourceFrom &&
      other.headers.join('\0') === this.headers.join('\0') &&
      other.alignments.join('\0') === this.alignments.join('\0') &&
      other.rowLineStarts.join('\0') === this.rowLineStarts.join('\0') &&
      other.rows.map((r) => r.join('\0')).join('\n') ===
        this.rows.map((r) => r.join('\0')).join('\n')
    );
  }

  toDOM(view) {
    const wrap = document.createElement('div');
    wrap.className = 'nd-table-widget';

    const table = document.createElement('table');
    const thead = document.createElement('thead');
    const htr = document.createElement('tr');
    this.headers.forEach((cell, idx) => {
      const th = document.createElement('th');
      if (this.alignments[idx]) th.style.textAlign = this.alignments[idx];
      th.innerHTML = renderInlineSimple(cell);
      th.addEventListener('mousedown', (e) => {
        if (e.target instanceof Element && e.target.closest('[data-wikilink]')) return;
        e.preventDefault();
        view.dispatch({ selection: { anchor: this.sourceFrom }, scrollIntoView: true });
        view.focus();
      });
      htr.appendChild(th);
    });
    thead.appendChild(htr);
    table.appendChild(thead);

    const tbody = document.createElement('tbody');
    this.rows.forEach((row, rIdx) => {
      const tr = document.createElement('tr');
      const linePos = this.rowLineStarts[rIdx] ?? this.sourceFrom;
      this.headers.forEach((_h, cIdx) => {
        const td = document.createElement('td');
        if (this.alignments[cIdx]) td.style.textAlign = this.alignments[cIdx];
        td.innerHTML = renderInlineSimple(row[cIdx] ?? '');
        td.addEventListener('mousedown', (e) => {
          if (e.target instanceof Element && e.target.closest('[data-wikilink]')) return;
          e.preventDefault();
          view.dispatch({ selection: { anchor: linePos }, scrollIntoView: true });
          view.focus();
        });
        tr.appendChild(td);
      });
      tbody.appendChild(tr);
    });
    table.appendChild(tbody);
    wrap.appendChild(table);
    return wrap;
  }

  ignoreEvent(event) {
    // Let wikilink clicks bubble to the editor's wikilink click handler.
    if (event.target instanceof Element && event.target.closest('[data-wikilink]')) {
      return false;
    }
    return true;
  }
}

class DetailsWidget extends WidgetType {
  constructor(summary, body, sourceFrom) {
    super();
    this.summary = summary;
    this.body = body;
    this.sourceFrom = sourceFrom;
  }

  eq(other) {
    return (
      other.summary === this.summary &&
      other.body === this.body &&
      other.sourceFrom === this.sourceFrom
    );
  }

  toDOM(view) {
    const details = document.createElement('details');
    details.className = 'nd-details-widget';

    const sum = document.createElement('summary');
    sum.className = 'nd-details-summary';
    const sumText = document.createElement('span');
    sumText.innerHTML = renderInlineSimple(this.summary);
    sum.appendChild(sumText);

    const editBtn = document.createElement('button');
    editBtn.type = 'button';
    editBtn.className = 'nd-details-edit';
    editBtn.textContent = 'Edit';
    editBtn.title = 'Edit raw HTML toggle';
    editBtn.addEventListener('mousedown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      view.dispatch({ selection: { anchor: this.sourceFrom }, scrollIntoView: true });
      view.focus();
    });
    sum.appendChild(editBtn);

    const content = document.createElement('div');
    content.className = 'nd-details-body';
    const lines = this.body.split('\n');
    content.innerHTML = lines.map((l) => renderInlineSimple(l)).join('<br>');

    details.appendChild(sum);
    details.appendChild(content);
    return details;
  }

  ignoreEvent(event) {
    if (event.target instanceof Element && event.target.closest('[data-wikilink]')) {
      return false;
    }
    return true;
  }
}

const HTML_LIVE_DEFAULT_HEIGHT = 260;
const HTML_LIVE_MIN_HEIGHT = 140;
const HTML_LIVE_MAX_HEIGHT = 900;
const htmlLiveHeights = new Map();

function clampHtmlLiveHeight(px) {
  return Math.max(HTML_LIVE_MIN_HEIGHT, Math.min(HTML_LIVE_MAX_HEIGHT, Math.round(px)));
}

class HtmlLiveWidget extends WidgetType {
  constructor(html, sourceFrom, getHtmlLiveCallbacks) {
    super();
    this.html = html;
    this.sourceFrom = sourceFrom;
    this.getHtmlLiveCallbacks = getHtmlLiveCallbacks;
  }

  eq(other) {
    return other.html === this.html && other.sourceFrom === this.sourceFrom;
  }

  toDOM(view) {
    const heightKey = `${this.sourceFrom}:${this.html.length}`;
    let currentHeight = htmlLiveHeights.has(heightKey)
      ? clampHtmlLiveHeight(htmlLiveHeights.get(heightKey))
      : HTML_LIVE_DEFAULT_HEIGHT;

    const wrap = document.createElement('div');
    wrap.className = 'nd-html-live-widget';
    wrap.__ndDestroyed = false;
    wrap.__ndStagedUrl = null;
    wrap.__ndStageSeq = 0;

    const header = document.createElement('div');
    header.className = 'nd-html-live-header';

    const badge = document.createElement('span');
    badge.className = 'nd-html-live-badge';
    badge.textContent = 'HTML Live · Sandboxed';
    header.appendChild(badge);

    const actions = document.createElement('div');
    actions.className = 'nd-html-live-actions';

    const refreshBtn = document.createElement('button');
    refreshBtn.type = 'button';
    refreshBtn.className = 'nd-html-live-btn';
    refreshBtn.textContent = 'Refresh';
    refreshBtn.title = 'Reload sandboxed HTML preview';

    const resetBtn = document.createElement('button');
    resetBtn.type = 'button';
    resetBtn.className = 'nd-html-live-btn';
    resetBtn.textContent = 'Reset Height';
    resetBtn.title = `Reset height to ${HTML_LIVE_DEFAULT_HEIGHT}px`;

    const editBtn = document.createElement('button');
    editBtn.type = 'button';
    editBtn.className = 'nd-html-live-btn nd-html-live-edit';
    editBtn.textContent = 'Edit';
    editBtn.title = 'Edit raw html-live block';
    editBtn.addEventListener('mousedown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      view.dispatch({ selection: { anchor: this.sourceFrom }, scrollIntoView: true });
      view.focus();
    });

    actions.appendChild(refreshBtn);
    actions.appendChild(resetBtn);
    actions.appendChild(editBtn);
    header.appendChild(actions);
    wrap.appendChild(header);

    const body = document.createElement('div');
    body.className = 'nd-html-live-body';
    body.style.height = `${currentHeight}px`;
    wrap.appendChild(body);

    const applyHeight = (px) => {
      currentHeight = clampHtmlLiveHeight(px);
      body.style.height = `${currentHeight}px`;
      htmlLiveHeights.set(heightKey, currentHeight);
    };

    const resetHeight = () => {
      currentHeight = HTML_LIVE_DEFAULT_HEIGHT;
      body.style.height = `${currentHeight}px`;
      htmlLiveHeights.delete(heightKey);
    };

    resetBtn.addEventListener('mousedown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      resetHeight();
    });

    const getCallbacks = () =>
      typeof this.getHtmlLiveCallbacks === 'function' ? this.getHtmlLiveCallbacks() : {};

    const cbs = getCallbacks();
    const onStageHtml = cbs && typeof cbs.onStageHtml === 'function' ? cbs.onStageHtml : null;

    if (!onStageHtml) {
      refreshBtn.disabled = true;
      const notice = document.createElement('div');
      notice.className = 'nd-html-live-fallback';
      const label = document.createElement('div');
      label.className = 'nd-html-live-fallback-label';
      label.textContent = 'Sandboxed HTML preview unavailable (no host staging callback).';
      notice.appendChild(label);
      const pre = document.createElement('pre');
      pre.className = 'nd-html-live-fallback-src';
      pre.textContent = this.html;
      notice.appendChild(pre);
      body.appendChild(notice);
    } else {
      const iframe = document.createElement('iframe');
      iframe.className = 'nd-html-live-frame';
      iframe.setAttribute('sandbox', 'allow-scripts');
      iframe.setAttribute('referrerpolicy', 'no-referrer');
      iframe.title = 'Sandboxed HTML live block';
      body.appendChild(iframe);

      const loading = document.createElement('div');
      loading.className = 'nd-html-live-loading';
      loading.textContent = 'Loading sandboxed preview…';

      const releaseCurrentUrl = () => {
        const url = wrap.__ndStagedUrl;
        wrap.__ndStagedUrl = null;
        if (url) {
          const curCbs = getCallbacks();
          if (curCbs && typeof curCbs.onReleaseHtml === 'function') {
            try { curCbs.onReleaseHtml(url); } catch (_err) { /* ignore */ }
          }
        }
      };

      const clearError = () => {
        const prev = body.querySelector('.nd-html-live-fallback');
        if (prev && prev.parentNode) prev.parentNode.removeChild(prev);
      };

      const loadPreview = () => {
        const curCbs = getCallbacks();
        const stager = curCbs && typeof curCbs.onStageHtml === 'function' ? curCbs.onStageHtml : null;
        if (!stager || wrap.__ndDestroyed) return;
        const seq = ++wrap.__ndStageSeq;
        clearError();
        if (!iframe.parentNode) body.appendChild(iframe);
        if (!loading.parentNode) body.appendChild(loading);
        releaseCurrentUrl();

        Promise.resolve()
          .then(() => stager(this.html))
          .then((url) => {
            if (wrap.__ndDestroyed || seq !== wrap.__ndStageSeq) {
              if (url && curCbs && typeof curCbs.onReleaseHtml === 'function') {
                try { curCbs.onReleaseHtml(url); } catch (_err) { /* ignore */ }
              }
              return;
            }
            if (loading.parentNode) loading.parentNode.removeChild(loading);
            if (typeof url === 'string' && url.length > 0) {
              wrap.__ndStagedUrl = url;
              iframe.src = url;
            } else {
              if (iframe.parentNode) iframe.parentNode.removeChild(iframe);
              const err = document.createElement('div');
              err.className = 'nd-html-live-fallback';
              err.textContent = 'Preview could not be staged.';
              body.appendChild(err);
            }
          })
          .catch((e) => {
            if (wrap.__ndDestroyed || seq !== wrap.__ndStageSeq) return;
            if (loading.parentNode) loading.parentNode.removeChild(loading);
            if (iframe.parentNode) iframe.parentNode.removeChild(iframe);
            const err = document.createElement('div');
            err.className = 'nd-html-live-fallback';
            err.textContent = `Preview error: ${e && e.message ? e.message : String(e)}`;
            body.appendChild(err);
          });
      };

      refreshBtn.addEventListener('mousedown', (e) => {
        e.preventDefault();
        e.stopPropagation();
        loadPreview();
      });

      loadPreview();
    }

    // Bottom pointer-event resize handle (no HTML5 drag-and-drop)
    const handle = document.createElement('div');
    handle.className = 'nd-html-live-resize';
    handle.title = 'Drag to resize height (double-click to reset)';
    handle.setAttribute('role', 'separator');
    handle.setAttribute('aria-orientation', 'horizontal');

    const grip = document.createElement('span');
    grip.className = 'nd-html-live-resize-grip';
    handle.appendChild(grip);

    let dragging = false;
    let pointerId = null;
    let startY = 0;
    let startHeight = currentHeight;

    const finishDrag = (e) => {
      if (!dragging) return;
      dragging = false;
      wrap.classList.remove('is-resizing');
      if (pointerId != null && typeof handle.releasePointerCapture === 'function') {
        try {
          if (handle.hasPointerCapture(pointerId)) {
            handle.releasePointerCapture(pointerId);
          }
        } catch (_err) { /* ignore */ }
      }
      pointerId = null;
      if (e) e.stopPropagation();
    };

    handle.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      dragging = true;
      pointerId = e.pointerId;
      startY = e.clientY;
      startHeight = body.getBoundingClientRect().height || currentHeight;
      wrap.classList.add('is-resizing');
      if (typeof handle.setPointerCapture === 'function') {
        try { handle.setPointerCapture(e.pointerId); } catch (_err) { /* ignore */ }
      }
    });

    handle.addEventListener('pointermove', (e) => {
      if (!dragging || e.pointerId !== pointerId) return;
      e.preventDefault();
      e.stopPropagation();
      applyHeight(startHeight + (e.clientY - startY));
    });

    handle.addEventListener('pointerup', finishDrag);
    handle.addEventListener('pointercancel', finishDrag);
    handle.addEventListener('dblclick', (e) => {
      e.preventDefault();
      e.stopPropagation();
      resetHeight();
    });

    wrap.appendChild(handle);
    return wrap;
  }

  destroy(dom) {
    dom.__ndDestroyed = true;
    const url = dom.__ndStagedUrl;
    dom.__ndStagedUrl = null;
    if (url) {
      const cbs = typeof this.getHtmlLiveCallbacks === 'function'
        ? this.getHtmlLiveCallbacks()
        : {};
      if (cbs && typeof cbs.onReleaseHtml === 'function') {
        try { cbs.onReleaseHtml(url); } catch (_err) { /* ignore */ }
      }
    }
  }

  ignoreEvent() {
    return true;
  }
}

class HorizontalRuleWidget extends WidgetType {
  eq() {
    return true;
  }

  toDOM() {
    const hr = document.createElement('hr');
    hr.className = 'nd-hr-widget';
    return hr;
  }

  ignoreEvent() {
    return false;
  }
}

class WikilinkPillWidget extends WidgetType {
  constructor(target, label, isEmbed) {
    super();
    this.target = target;
    this.label = label;
    this.isEmbed = isEmbed;
  }

  eq(other) {
    return (
      other.target === this.target &&
      other.label === this.label &&
      other.isEmbed === this.isEmbed
    );
  }

  toDOM() {
    const span = document.createElement('span');
    span.className = this.isEmbed ? 'nd-embed-pill' : 'nd-wikilink';
    span.setAttribute('data-wikilink', this.target);
    span.title = this.isEmbed ? `Embed: ${this.target}` : `Open: ${this.target}`;
    span.textContent = this.isEmbed ? `⊞ ${this.label}` : this.label;
    return span;
  }

  ignoreEvent() {
    return false;
  }
}

// ---------------------------------------------------------------------------
// Parsing helpers
// ---------------------------------------------------------------------------

function parseTableRow(lineText) {
  let trimmed = lineText.trim();
  if (trimmed.startsWith('|')) trimmed = trimmed.slice(1);
  if (trimmed.endsWith('|')) trimmed = trimmed.slice(0, -1);
  return trimmed.split('|').map((c) => c.trim());
}

function parseTableAlignments(sepText) {
  return parseTableRow(sepText).map((cell) => {
    const left = cell.startsWith(':');
    const right = cell.endsWith(':');
    if (left && right) return 'center';
    if (right) return 'right';
    if (left) return 'left';
    return '';
  });
}

function overlapsRange(ranges, from, to) {
  for (const r of ranges) {
    if (from < r.to && to > r.from) return true;
  }
  return false;
}

// ---------------------------------------------------------------------------
// Decoration builder
// ---------------------------------------------------------------------------

function buildLiveDecorations(state, getHtmlLiveCallbacks) {
  const doc = state.doc;
  const decos = [];
  const blockReplaced = []; // { from, to } for multi-line replaced widgets
  const codeBlockLines = new Set(); // 1-based line numbers inside fenced code blocks
  const inlineReplaced = []; // { from, to } for inline replaced widgets/marks

  // Pass 1: Identify fenced code blocks, $$...$$ math blocks, <details> blocks, and GFM tables.
  let inFence = false;
  let fenceChar = '';
  let fenceLen = 0;

  let lineNo = 1;
  while (lineNo <= doc.lines) {
    const line = doc.line(lineNo);
    const text = line.text;

    // Fenced code block tracking (including sandboxed `html-live` blocks)
    const fenceMatch = /^\s*(`{3,}|~{3,})(.*)$/.exec(text);
    if (fenceMatch) {
      const marker = fenceMatch[1];
      const info = (fenceMatch[2] || '').trim().toLowerCase();
      if (!inFence) {
        // Detect fenced `html-live` block when cursor is outside.
        if (info === 'html-live' || info.startsWith('html-live ')) {
          let endNo = lineNo + 1;
          let foundClose = false;
          while (endNo <= doc.lines) {
            const eText = doc.line(endNo).text;
            const eMatch = /^\s*(`{3,}|~{3,})\s*$/.exec(eText);
            if (eMatch && eMatch[1][0] === marker[0] && eMatch[1].length >= marker.length) {
              foundClose = true;
              break;
            }
            endNo++;
          }
          if (foundClose) {
            const endLine = doc.line(endNo);
            if (!selectionTouches(state, line.from, endLine.to)) {
              const html = line.to + 1 <= endLine.from
                ? doc.sliceString(line.to + 1, endLine.from)
                : '';
              decos.push(
                Decoration.replace({
                  widget: new HtmlLiveWidget(html, line.from, getHtmlLiveCallbacks),
                  block: true,
                }).range(line.from, endLine.to)
              );
              blockReplaced.push({ from: line.from, to: endLine.to });
              lineNo = endNo + 1;
              continue;
            }
          }
        }
        inFence = true;
        fenceChar = marker[0];
        fenceLen = marker.length;
        codeBlockLines.add(lineNo);
        decos.push(Decoration.line({ class: 'nd-codeblock-line nd-codeblock-edge' }).range(line.from));
        lineNo++;
        continue;
      } else if (marker[0] === fenceChar && marker.length >= fenceLen && /^\s*(`{3,}|~{3,})\s*$/.test(text)) {
        codeBlockLines.add(lineNo);
        decos.push(Decoration.line({ class: 'nd-codeblock-line nd-codeblock-edge' }).range(line.from));
        inFence = false;
        fenceChar = '';
        fenceLen = 0;
        lineNo++;
        continue;
      }
    }

    if (inFence) {
      codeBlockLines.add(lineNo);
      decos.push(Decoration.line({ class: 'nd-codeblock-line' }).range(line.from));
      lineNo++;
      continue;
    }

    // Block math: $$ ... $$ (single-line or multi-line)
    const trimmed = text.trim();
    if (trimmed.startsWith('$$')) {
      if (trimmed.length > 4 && trimmed.endsWith('$$')) {
        // Single-line display math $$ expr $$
        const expr = trimmed.slice(2, -2).trim();
        if (!selectionTouches(state, line.from, line.to)) {
          decos.push(
            Decoration.replace({
              widget: new MathWidget(expr, true, line.from),
              block: true,
            }).range(line.from, line.to)
          );
          blockReplaced.push({ from: line.from, to: line.to });
        }
        lineNo++;
        continue;
      } else if (trimmed === '$$') {
        let endNo = lineNo + 1;
        while (endNo <= doc.lines && doc.line(endNo).text.trim() !== '$$') {
          endNo++;
        }
        if (endNo <= doc.lines) {
          const endLine = doc.line(endNo);
          const expr = doc.sliceString(line.to + 1, endLine.from).trim();
          if (!selectionTouches(state, line.from, endLine.to)) {
            decos.push(
              Decoration.replace({
                widget: new MathWidget(expr, true, line.from),
                block: true,
              }).range(line.from, endLine.to)
            );
            blockReplaced.push({ from: line.from, to: endLine.to });
          }
          lineNo = endNo + 1;
          continue;
        }
      }
    }

    // Collapsible <details><summary>...</summary>...</details> block
    if (/^\s*<details[\s>]/i.test(text)) {
      let endNo = lineNo;
      let foundClose = /<\/details>/i.test(text);
      while (!foundClose && endNo < doc.lines && endNo - lineNo < 200) {
        endNo++;
        if (/<\/details>/i.test(doc.line(endNo).text)) {
          foundClose = true;
        }
      }
      if (foundClose) {
        const endLine = doc.line(endNo);
        const rawBlock = doc.sliceString(line.from, endLine.to);
        const sumMatch = /<summary[^>]*>([\s\S]*?)<\/summary>/i.exec(rawBlock);
        const summary = sumMatch ? sumMatch[1].trim() : 'Details';
        const afterSum = sumMatch
          ? rawBlock.slice(sumMatch.index + sumMatch[0].length)
          : rawBlock.replace(/^[\s\S]*?<details[^>]*>/i, '');
        const body = afterSum.replace(/<\/details>\s*$/i, '').trim();

        if (!selectionTouches(state, line.from, endLine.to)) {
          decos.push(
            Decoration.replace({
              widget: new DetailsWidget(summary, body, line.from),
              block: true,
            }).range(line.from, endLine.to)
          );
          blockReplaced.push({ from: line.from, to: endLine.to });
        }
        lineNo = endNo + 1;
        continue;
      }
    }

    // GFM Table: header row with `|` followed by separator row `| --- | --- |`
    if (text.includes('|') && lineNo + 1 <= doc.lines) {
      const nextLine = doc.line(lineNo + 1);
      if (TABLE_SEP_RE.test(nextLine.text)) {
        const headers = parseTableRow(text);
        const alignments = parseTableAlignments(nextLine.text);
        const rows = [];
        const rowLineStarts = [];
        let endNo = lineNo + 1;
        while (endNo + 1 <= doc.lines) {
          const rLine = doc.line(endNo + 1);
          if (!rLine.text.trim() || !rLine.text.includes('|')) break;
          rows.push(parseTableRow(rLine.text));
          rowLineStarts.push(rLine.from);
          endNo++;
        }
        const endLine = doc.line(endNo);
        if (!selectionTouches(state, line.from, endLine.to)) {
          decos.push(
            Decoration.replace({
              widget: new TableWidget(headers, rows, alignments, line.from, rowLineStarts),
              block: true,
            }).range(line.from, endLine.to)
          );
          blockReplaced.push({ from: line.from, to: endLine.to });
        }
        lineNo = endNo + 1;
        continue;
      }
    }

    lineNo++;
  }

  // Pass 2: Line-level decorations (headings, tasks, callouts, blockquotes, horizontal rules)
  let activeCallout = null;
  for (let n = 1; n <= doc.lines; n++) {
    if (codeBlockLines.has(n)) {
      activeCallout = null;
      continue;
    }
    const line = doc.line(n);
    if (overlapsRange(blockReplaced, line.from, line.to)) {
      activeCallout = null;
      continue;
    }

    const text = line.text;
    const isActiveLine = selectionTouches(state, line.from, line.to);

    // Callout header
    const calloutMatch = CALLOUT_HEAD_RE.exec(text);
    if (calloutMatch) {
      const type = calloutMatch[2].toUpperCase();
      if (CALLOUT_TYPES.has(type)) {
        activeCallout = type;
        decos.push(
          Decoration.line({
            class: `nd-callout nd-callout-head nd-callout-${type.toLowerCase()}`,
          }).range(line.from)
        );
        if (!isActiveLine) {
          decos.push(
            Decoration.replace({
              widget: new CalloutBadgeWidget(type, calloutMatch[3] || ''),
            }).range(line.from, line.to)
          );
          inlineReplaced.push({ from: line.from, to: line.to });
        }
        continue;
      }
    }

    // Callout continuation or plain blockquote
    if (/^\s*>/.test(text)) {
      if (activeCallout) {
        decos.push(
          Decoration.line({
            class: `nd-callout nd-callout-body nd-callout-${activeCallout.toLowerCase()}`,
          }).range(line.from)
        );
      } else {
        decos.push(Decoration.line({ class: 'nd-blockquote-line' }).range(line.from));
      }
    } else {
      activeCallout = null;
    }

    // Headings
    const hMatch = HEADING_RE.exec(text);
    if (hMatch) {
      const level = hMatch[1].length;
      decos.push(Decoration.line({ class: `nd-heading nd-h${level}` }).range(line.from));
      if (!isActiveLine) {
        const markerEnd = line.from + hMatch[0].length;
        decos.push(Decoration.replace({}).range(line.from, markerEnd));
        inlineReplaced.push({ from: line.from, to: markerEnd });
      }
      continue;
    }

    // Task checkboxes (clickable even on active line unless cursor is right inside `[ ]`)
    const taskMatch = TASK_RE.exec(text);
    if (taskMatch) {
      const bracketFrom = line.from + taskMatch[1].length;
      const bracketTo = bracketFrom + 3;
      const checked = taskMatch[2].toLowerCase() === 'x';
      if (checked) {
        decos.push(Decoration.line({ class: 'nd-task-done' }).range(line.from));
      }
      const cursorInBracket = state.selection.ranges.some(
        (r) => r.from >= bracketFrom && r.to <= bracketTo && r.empty
      );
      if (!cursorInBracket) {
        decos.push(
          Decoration.replace({
            widget: new TaskCheckboxWidget(checked, bracketFrom),
          }).range(bracketFrom, bracketTo)
        );
        inlineReplaced.push({ from: bracketFrom, to: bracketTo });
      }
    }

    // Horizontal rule
    if (HR_RE.test(text) && !isActiveLine) {
      decos.push(
        Decoration.replace({
          widget: new HorizontalRuleWidget(),
        }).range(line.from, line.to)
      );
      inlineReplaced.push({ from: line.from, to: line.to });
      continue;
    }
  }

  // Pass 3: Inline syntax-tree marks (bold, italic, strikethrough, inline code)
  const tree = syntaxTree(state);
  tree.iterate({
    enter(node) {
      if (
        node.name === 'StrongEmphasis' ||
        node.name === 'Emphasis' ||
        node.name === 'Strikethrough' ||
        node.name === 'InlineCode'
      ) {
        // Only the inline nodes are filtered: the Document and other ancestors
        // start on, or overlap, code and widget blocks but must still be walked.
        if (codeBlockLines.has(doc.lineAt(node.from).number)) return false;
        if (overlapsRange(blockReplaced, node.from, node.to)) return false;

        const cls =
          node.name === 'StrongEmphasis'
            ? 'nd-strong'
            : node.name === 'Emphasis'
              ? 'nd-em'
              : node.name === 'Strikethrough'
                ? 'nd-strike'
                : 'nd-inline-code';

        decos.push(Decoration.mark({ class: cls }).range(node.from, node.to));

        if (!selectionTouches(state, node.from, node.to)) {
          const markName =
            node.name === 'InlineCode'
              ? 'CodeMark'
              : node.name === 'Strikethrough'
                ? 'StrikethroughMark'
                : 'EmphasisMark';
          let child = node.node.firstChild;
          while (child) {
            if (child.name === markName && !overlapsRange(inlineReplaced, child.from, child.to)) {
              decos.push(Decoration.replace({}).range(child.from, child.to));
              inlineReplaced.push({ from: child.from, to: child.to });
            }
            child = child.nextSibling;
          }
        }
      }
      return undefined;
    },
  });

  // Pass 4: Inline math ($...$) and wikilinks ([[...]] / ![[...]]) on non-code lines
  for (let n = 1; n <= doc.lines; n++) {
    if (codeBlockLines.has(n)) continue;
    const line = doc.line(n);
    if (overlapsRange(blockReplaced, line.from, line.to)) continue;
    if (line.from === line.to) continue;

    const text = line.text;

    // Inline KaTeX math
    INLINE_MATH_RE.lastIndex = 0;
    let m;
    while ((m = INLINE_MATH_RE.exec(text)) !== null) {
      const from = line.from + m.index;
      const to = from + m[0].length;
      if (overlapsRange(inlineReplaced, from, to)) continue;
      if (selectionTouches(state, from, to)) continue;
      // Avoid matching inside inline code spans
      const before = text.slice(0, m.index);
      const backticksBefore = (before.match(/`/g) || []).length;
      if (backticksBefore % 2 === 1) continue;

      decos.push(
        Decoration.replace({
          widget: new MathWidget(m[1], false, from),
        }).range(from, to)
      );
      inlineReplaced.push({ from, to });
    }

    // Wikilinks & embeds
    WIKILINK_RE.lastIndex = 0;
    while ((m = WIKILINK_RE.exec(text)) !== null) {
      const from = line.from + m.index;
      const to = from + m[0].length;
      if (overlapsRange(inlineReplaced, from, to)) continue;
      const before = text.slice(0, m.index);
      const backticksBefore = (before.match(/`/g) || []).length;
      if (backticksBefore % 2 === 1) continue;

      const isEmbed = m[1] === '!';
      const target = (m[2] || '').trim();
      const label = (m[3] && m[3].trim()) || target;

      if (!selectionTouches(state, from, to)) {
        decos.push(
          Decoration.replace({
            widget: new WikilinkPillWidget(target, label, isEmbed),
          }).range(from, to)
        );
        inlineReplaced.push({ from, to });
      } else {
        decos.push(
          Decoration.mark({
            class: isEmbed ? 'nd-embed-raw' : 'nd-wikilink-raw',
            attributes: { 'data-wikilink': target },
          }).range(from, to)
        );
      }
    }
  }

  return Decoration.set(decos, true);
}

/**
 * StateField providing live-preview decorations whenever enabled.
 */
export function createLivePreviewExtension(initialEnabled = true, getHtmlLiveCallbacks = null) {
  const modeField = StateField.define({
    create: () => initialEnabled,
    update(value, tr) {
      for (const e of tr.effects) {
        if (e.is(setLivePreviewModeEffect)) return Boolean(e.value);
      }
      return value;
    },
  });

  const decoField = StateField.define({
    create(state) {
      return state.field(modeField)
        ? buildLiveDecorations(state, getHtmlLiveCallbacks)
        : Decoration.none;
    },
    update(value, tr) {
      const enabled = tr.state.field(modeField);
      if (!enabled) return Decoration.none;
      const modeChanged = tr.effects.some((e) => e.is(setLivePreviewModeEffect));
      if (tr.docChanged || tr.selection || modeChanged) {
        return buildLiveDecorations(tr.state, getHtmlLiveCallbacks);
      }
      return value;
    },
    provide: (f) => EditorView.decorations.from(f),
  });

  return [modeField, decoField];
}

// ---------------------------------------------------------------------------
// Floating Selection Bubble Toolbar
// ---------------------------------------------------------------------------

function toggleInlineWrap(view, openMark, closeMark = openMark) {
  const { state } = view;
  const sel = state.selection.main;
  if (sel.empty) return;

  const from = sel.from;
  const to = sel.to;
  const text = state.sliceDoc(from, to);
  const oLen = openMark.length;
  const cLen = closeMark.length;

  // Unwrap if markers are inside the selection
  if (text.length >= oLen + cLen && text.startsWith(openMark) && text.endsWith(closeMark)) {
    const inner = text.slice(oLen, text.length - cLen);
    view.dispatch({
      changes: { from, to, insert: inner },
      selection: { anchor: from, head: from + inner.length },
    });
    view.focus();
    return;
  }

  // Unwrap if markers sit immediately outside the selection
  const before = state.sliceDoc(Math.max(0, from - oLen), from);
  const after = state.sliceDoc(to, Math.min(state.doc.length, to + cLen));
  if (before === openMark && after === closeMark) {
    view.dispatch({
      changes: [
        { from: from - oLen, to: from, insert: '' },
        { from: to, to: to + cLen, insert: '' },
      ],
      selection: { anchor: from - oLen, head: to - oLen },
    });
    view.focus();
    return;
  }

  // Otherwise wrap the selection
  view.dispatch({
    changes: { from, to, insert: `${openMark}${text}${closeMark}` },
    selection: { anchor: from + oLen, head: from + oLen + text.length },
  });
  view.focus();
}

function insertLink(view) {
  const { state } = view;
  const sel = state.selection.main;
  if (sel.empty) return;
  const text = state.sliceDoc(sel.from, sel.to);
  const placeholder = 'url';
  const insert = `[${text}](${placeholder})`;
  const urlStart = sel.from + text.length + 3;
  view.dispatch({
    changes: { from: sel.from, to: sel.to, insert },
    selection: { anchor: urlStart, head: urlStart + placeholder.length },
  });
  view.focus();
}

function cycleHeading(view) {
  const { state } = view;
  const sel = state.selection.main;
  const line = state.doc.lineAt(sel.from);
  const m = /^(#{1,6})\s+/.exec(line.text);
  let nextPrefix = '# ';
  let removeLen = 0;
  if (m) {
    removeLen = m[0].length;
    const level = m[1].length;
    if (level === 1) nextPrefix = '## ';
    else if (level === 2) nextPrefix = '### ';
    else nextPrefix = '';
  }
  const delta = nextPrefix.length - removeLen;
  view.dispatch({
    changes: { from: line.from, to: line.from + removeLen, insert: nextPrefix },
    selection: {
      anchor: Math.max(line.from, sel.from + delta),
      head: Math.max(line.from, sel.to + delta),
    },
  });
  view.focus();
}

const BUBBLE_ACTIONS = [
  {
    id: 'bold',
    label: 'B',
    title: 'Bold (**text**)',
    cls: 'nd-bubble-bold',
    run: (view) => toggleInlineWrap(view, '**'),
  },
  {
    id: 'italic',
    label: 'I',
    title: 'Italic (*text*)',
    cls: 'nd-bubble-italic',
    run: (view) => toggleInlineWrap(view, '*'),
  },
  {
    id: 'code',
    label: '</>',
    title: 'Inline code (`code`)',
    cls: 'nd-bubble-code',
    run: (view) => toggleInlineWrap(view, '`'),
  },
  {
    id: 'link',
    label: 'Link',
    title: 'Link ([text](url))',
    cls: 'nd-bubble-link',
    svg: '<svg viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6.8 9.2a3 3 0 0 0 4.24 0l2.12-2.12a3 3 0 0 0-4.24-4.24L7.7 4.06"/><path d="M9.2 6.8a3 3 0 0 0-4.24 0L2.84 8.92a3 3 0 0 0 4.24 4.24L8.3 11.94"/></svg>',
    run: insertLink,
  },
  {
    id: 'math',
    label: '$',
    title: 'Inline math ($expr$)',
    cls: 'nd-bubble-math',
    run: (view) => toggleInlineWrap(view, '$'),
  },
  {
    id: 'highlight',
    label: 'Mark',
    title: 'Highlight (==text==)',
    cls: 'nd-bubble-highlight',
    svg: '<svg viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9.5 2.5l4 4L6.2 13.8H2.2v-4L9.5 2.5z"/><path d="M2 14.5h12"/></svg>',
    run: (view) => toggleInlineWrap(view, '=='),
  },
  {
    id: 'heading',
    label: 'H',
    title: 'Toggle heading (# / ## / ###)',
    cls: 'nd-bubble-heading',
    run: cycleHeading,
  },
];

/**
 * Floating selection bubble toolbar for Markdown modes (`live` and `raw`).
 * Stays clamped within the editor viewport bounds and flips below selection near top edge.
 */
export function createSelectionBubbleExtension(getMode) {
  return ViewPlugin.fromClass(
    class SelectionBubblePlugin {
      constructor(view) {
        this.view = view;
        this.dom = document.createElement('div');
        this.dom.className = 'nd-bubble-toolbar';
        this.dom.setAttribute('role', 'toolbar');
        this.dom.setAttribute('aria-label', 'Text formatting');
        this.dom.hidden = true;

        BUBBLE_ACTIONS.forEach((act) => {
          const btn = document.createElement('button');
          btn.type = 'button';
          btn.className = `nd-bubble-btn ${act.cls || ''}`.trim();
          btn.title = act.title;
          btn.setAttribute('aria-label', act.title);
          if (act.svg) {
            btn.innerHTML = act.svg;
          } else {
            btn.textContent = act.label;
          }
          btn.addEventListener('mousedown', (e) => {
            e.preventDefault();
            e.stopPropagation();
            act.run(this.view);
          });
          this.dom.appendChild(btn);
        });

        view.dom.appendChild(this.dom);

        this.rafId = null;
        this.onScroll = () => this.schedulePosition();
        this.onResize = () => this.schedulePosition();
        view.scrollDOM.addEventListener('scroll', this.onScroll, { passive: true });
        window.addEventListener('resize', this.onResize, { passive: true });
        this.schedulePosition();
      }

      update(update) {
        if (
          update.selectionSet ||
          update.docChanged ||
          update.geometryChanged ||
          update.focusChanged ||
          update.viewportChanged
        ) {
          this.schedulePosition();
        }
      }

      schedulePosition() {
        if (this.rafId != null) return;
        this.rafId = requestAnimationFrame(() => {
          this.rafId = null;
          this.position();
        });
      }

      hide() {
        this.dom.hidden = true;
        this.dom.classList.remove('is-visible');
      }

      position() {
        const view = this.view;
        const mode = typeof getMode === 'function' ? getMode() : 'live';
        if (mode !== 'live' && mode !== 'raw') {
          this.hide();
          return;
        }
        if (view.state.readOnly || !view.hasFocus) {
          this.hide();
          return;
        }

        const sel = view.state.selection.main;
        if (sel.empty) {
          this.hide();
          return;
        }
        const selectedText = view.state.sliceDoc(sel.from, sel.to);
        if (!selectedText || !selectedText.trim()) {
          this.hide();
          return;
        }

        const fromCoords = view.coordsAtPos(sel.from);
        const toCoords = view.coordsAtPos(sel.to);
        if (!fromCoords || !toCoords) {
          this.hide();
          return;
        }

        const editorRect = view.dom.getBoundingClientRect();
        const boundsTop = Math.max(4, editorRect.top + 6);
        const boundsBottom = Math.min(window.innerHeight - 4, editorRect.bottom - 6);
        const boundsLeft = Math.max(4, editorRect.left + 8);
        const boundsRight = Math.min(window.innerWidth - 4, editorRect.right - 8);

        const selTop = Math.min(fromCoords.top, toCoords.top);
        const selBottom = Math.max(fromCoords.bottom, toCoords.bottom);

        // Hide if selection is completely scrolled outside the editor viewport
        if (selBottom < boundsTop || selTop > boundsBottom) {
          this.hide();
          return;
        }

        // Measure toolbar dimensions without flashing
        this.dom.hidden = false;
        this.dom.style.visibility = 'hidden';
        const tbRect = this.dom.getBoundingClientRect();
        const tbWidth = tbRect.width || 220;
        const tbHeight = tbRect.height || 34;

        // Horizontal center: handle multi-line selections cleanly
        let anchorX;
        if (Math.abs(fromCoords.top - toCoords.top) < 8) {
          anchorX = (fromCoords.left + toCoords.right) / 2;
        } else {
          anchorX = (fromCoords.left + Math.min(boundsRight, editorRect.left + editorRect.width / 2)) / 2;
        }
        let left = anchorX - tbWidth / 2;
        left = Math.max(boundsLeft, Math.min(boundsRight - tbWidth, left));

        // Vertical: prefer above selection; flip below if near top edge
        const gap = 8;
        let top = selTop - tbHeight - gap;
        if (top < boundsTop) {
          top = selBottom + gap;
        }
        top = Math.max(boundsTop, Math.min(boundsBottom - tbHeight, top));

        this.dom.style.left = `${Math.round(left)}px`;
        this.dom.style.top = `${Math.round(top)}px`;
        this.dom.style.visibility = 'visible';
        this.dom.classList.add('is-visible');
      }

      destroy() {
        if (this.rafId != null) {
          cancelAnimationFrame(this.rafId);
          this.rafId = null;
        }
        this.view.scrollDOM.removeEventListener('scroll', this.onScroll);
        window.removeEventListener('resize', this.onResize);
        if (this.dom.parentNode) {
          this.dom.parentNode.removeChild(this.dom);
        }
      }
    }
  );
}
