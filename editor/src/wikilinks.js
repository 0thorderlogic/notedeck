/**
 * `[[Wikilink]]` autocomplete and click handler.
 */

import { EditorView } from '@codemirror/view';

const WIKILINK_AT_POS_RE = /(!?)\[\[([^\]|\n]+)(?:\|([^\]\n]*))?\]\]/g;

/**
 * Creates an async completion source for `[[` and `![[` wikilinks.
 * @param {() => ((query: string) => Promise<Array<{path: string, name: string, title?: string, ext?: string, kind?: string}>> | null)} getOnQueryLinks
 */
export function createWikilinkSource(getOnQueryLinks) {
  return async function wikilinkSource(context) {
    const match = context.matchBefore(/\[\[([^\]\n]*)$/);
    if (!match) return null;

    const onQueryLinks = getOnQueryLinks();
    if (typeof onQueryLinks !== 'function') return null;

    const from = match.from + 2; // position right after `[[`
    const query = match.text.slice(2);

    let items = [];
    try {
      const result = await onQueryLinks(query);
      if (Array.isArray(result)) {
        items = result;
      }
    } catch (_err) {
      return null;
    }

    if (!items.length) return null;

    // Check whether closing `]]` already follows cursor
    const after = context.state.doc.sliceString(context.pos, context.pos + 2);
    const hasClosing = after === ']]';

    const options = items.map((item, idx) => {
      const displayTitle = (item.title && item.title.trim()) || item.name || item.path;
      const target = item.path || item.name || displayTitle;
      const extLabel = item.ext ? `.${String(item.ext).replace(/^\./, '')}` : item.kind || '';
      const detail =
        item.name && item.title && item.title !== item.name
          ? `${item.name}${extLabel ? ` (${extLabel})` : ''}`
          : extLabel || item.path || '';

      return {
        label: displayTitle,
        detail,
        type: item.kind === 'pdf' ? 'class' : item.kind === 'sheet' ? 'variable' : 'text',
        boost: items.length - idx,
        apply: (view, _completion, applyFrom, applyTo) => {
          const insert = hasClosing ? target : `${target}]]`;
          const cursorPos = hasClosing ? applyFrom + target.length + 2 : applyFrom + insert.length;
          view.dispatch({
            changes: { from: applyFrom, to: applyTo, insert },
            selection: { anchor: cursorPos },
            scrollIntoView: true,
          });
        },
      };
    });

    return {
      from,
      options,
      filter: false,
    };
  };
}

/**
 * Find the wikilink target at a given document offset, or null if none.
 */
export function findWikilinkAtPos(doc, pos) {
  const line = doc.lineAt(pos);
  const rel = pos - line.from;
  WIKILINK_AT_POS_RE.lastIndex = 0;
  let m;
  while ((m = WIKILINK_AT_POS_RE.exec(line.text)) !== null) {
    const start = m.index;
    const end = start + m[0].length;
    if (rel >= start && rel <= end) {
      return (m[2] || '').trim();
    }
  }
  return null;
}

/**
 * DOM click handler for wikilinks:
 * - In `live` mode: clicking a rendered `.nd-wikilink` or `.nd-embed` opens the link.
 * - In `raw` mode: Ctrl/Cmd+click on a `[[wikilink]]` opens the link.
 */
export function createWikilinkClickExtension(getOnOpenLink, getMode) {
  return EditorView.domEventHandlers({
    mousedown(event, view) {
      const onOpenLink = getOnOpenLink();
      if (typeof onOpenLink !== 'function') return false;

      const mode = getMode();

      // Clicking a rendered wikilink/embed mark or widget in live mode
      const targetEl = event.target instanceof Element
        ? event.target.closest('[data-wikilink]')
        : null;
      if (targetEl && mode === 'live' && event.button === 0 && !event.shiftKey && !event.altKey) {
        const link = targetEl.getAttribute('data-wikilink');
        if (link) {
          event.preventDefault();
          onOpenLink(link);
          return true;
        }
      }

      // Ctrl/Cmd+click in raw mode (or live mode fallback on raw cursor line)
      if ((event.ctrlKey || event.metaKey) && event.button === 0) {
        const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
        if (pos != null) {
          const link = findWikilinkAtPos(view.state.doc, pos);
          if (link) {
            event.preventDefault();
            onOpenLink(link);
            return true;
          }
        }
      }

      return false;
    },
  });
}
