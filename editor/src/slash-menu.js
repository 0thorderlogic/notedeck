/**
 * Slash command menu (`/` at line start or after whitespace)
 * using @codemirror/autocomplete.
 */

const SLASH_COMMANDS = [
  {
    label: 'Heading 1',
    applyText: '# ',
    cursorOffset: 2,
    detail: '#',
    info: 'Large section heading',
    boost: 100,
    keywords: 'h1 title heading1',
  },
  {
    label: 'Heading 2',
    applyText: '## ',
    cursorOffset: 3,
    detail: '##',
    info: 'Medium section heading',
    boost: 95,
    keywords: 'h2 subtitle heading2',
  },
  {
    label: 'Heading 3',
    applyText: '### ',
    cursorOffset: 4,
    detail: '###',
    info: 'Small section heading',
    boost: 90,
    keywords: 'h3 heading3',
  },
  {
    label: 'Checklist',
    applyText: '- [ ] ',
    cursorOffset: 6,
    detail: '- [ ]',
    info: 'Interactive task checkbox item',
    boost: 85,
    keywords: 'todo task checkbox check',
  },
  {
    label: 'Callout',
    applyText: '> [!NOTE]\n> ',
    cursorOffset: 12,
    detail: '[!NOTE]',
    info: 'Highlighted note/tip/warning block',
    boost: 80,
    keywords: 'note tip warning important caution admonition',
  },
  {
    label: 'Toggle',
    applyText: '<details>\n<summary>Title</summary>\n\nContent\n</details>',
    cursorOffset: 19,
    cursorSelectLen: 5,
    detail: '<details>',
    info: 'Collapsible toggle section',
    boost: 75,
    keywords: 'details summary collapse fold accordion',
  },
  {
    label: 'Table',
    applyText: '| Column 1 | Column 2 |\n| --- | --- |\n| Cell 1 | Cell 2 |',
    cursorOffset: 2,
    cursorSelectLen: 8,
    detail: 'GFM table',
    info: '2-column Markdown table',
    boost: 70,
    keywords: 'table grid gfm',
  },
  {
    label: 'Math Block',
    applyText: '$$\n\n$$',
    cursorOffset: 3,
    detail: '$$...$$',
    info: 'Display LaTeX / KaTeX equation',
    boost: 65,
    keywords: 'latex katex math equation formula',
  },
  {
    label: 'Code Block',
    applyText: '```\n\n```',
    cursorOffset: 3,
    detail: '```',
    info: 'Fenced code block',
    boost: 60,
    keywords: 'code snippet fenced pre',
  },
  {
    label: 'HTML Live Block',
    applyText: '```html-live\n<div>\n  Hello\n</div>\n```',
    cursorOffset: 13,
    cursorSelectLen: 20,
    detail: 'html-live',
    info: 'Sandboxed interactive HTML widget',
    boost: 55,
    keywords: 'html live widget sandbox embed interactive',
  },
  {
    label: 'Cross-Format Embed',
    applyText: '![[]]',
    cursorOffset: 3,
    detail: '![[...]]',
    info: 'Embed a note, PDF, sheet, or file',
    boost: 50,
    keywords: 'embed transclude pdf sheet image file link',
  },
];

function applySlashTemplate(view, from, to, cmd) {
  const start = from + cmd.cursorOffset;
  const end = cmd.cursorSelectLen ? start + cmd.cursorSelectLen : start;
  view.dispatch({
    changes: { from, to, insert: cmd.applyText },
    selection: { anchor: start, head: end },
    scrollIntoView: true,
  });
}

export function slashCommandSource(context) {
  // Match `/` at line start or immediately after whitespace, followed by optional query chars.
  const match = context.matchBefore(/(?:^|\s)\/([a-zA-Z0-9_-]*)$/);
  if (!match) return null;

  const fullText = match.text;
  const slashIdx = fullText.lastIndexOf('/');
  const from = match.from + slashIdx;
  const query = fullText.slice(slashIdx + 1).toLowerCase();

  // Do not trigger inside inline code or a fenced code block.
  const line = context.state.doc.lineAt(from);
  const textBeforeSlash = line.text.slice(0, from - line.from);
  if (/`[^`]*$/.test(textBeforeSlash)) {
    return null;
  }
  let inFence = false;
  let fenceChar = '';
  let fenceLen = 0;
  for (let n = 1; n < line.number; n++) {
    const lText = context.state.doc.line(n).text;
    const fMatch = /^\s*(`{3,}|~{3,})/.exec(lText);
    if (!fMatch) continue;
    const marker = fMatch[1];
    if (!inFence) {
      inFence = true;
      fenceChar = marker[0];
      fenceLen = marker.length;
    } else if (marker[0] === fenceChar && marker.length >= fenceLen && /^\s*(`{3,}|~{3,})\s*$/.test(lText)) {
      inFence = false;
      fenceChar = '';
      fenceLen = 0;
    }
  }
  if (inFence) {
    return null;
  }

  const options = SLASH_COMMANDS.filter((cmd) => {
    if (!query) return true;
    return (
      cmd.label.toLowerCase().includes(query) ||
      cmd.detail.toLowerCase().includes(query) ||
      cmd.keywords.includes(query)
    );
  }).map((cmd) => ({
    label: cmd.label,
    detail: cmd.detail,
    info: cmd.info,
    type: 'keyword',
    boost: cmd.boost,
    apply: (view, _completion, _from, _to) => {
      applySlashTemplate(view, from, context.pos, cmd);
    },
  }));

  if (!options.length) return null;

  return {
    from,
    options,
    filter: false,
  };
}
