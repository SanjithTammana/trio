import { useEffect, useRef } from 'react';
import { EditorState, type Extension } from '@codemirror/state';
import {
  EditorView,
  drawSelection,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
} from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import {
  bracketMatching,
  foldGutter,
  foldKeymap,
  indentOnInput,
  syntaxHighlighting,
  defaultHighlightStyle,
} from '@codemirror/language';
import { highlightSelectionMatches, searchKeymap } from '@codemirror/search';
import { closeBrackets, closeBracketsKeymap } from '@codemirror/autocomplete';
import { oneDark } from '@codemirror/theme-one-dark';
import { rust } from '@codemirror/lang-rust';
import { javascript } from '@codemirror/lang-javascript';
import { python } from '@codemirror/lang-python';
import { json } from '@codemirror/lang-json';
import { css } from '@codemirror/lang-css';
import { html } from '@codemirror/lang-html';
import { markdown } from '@codemirror/lang-markdown';

function languageExtension(path: string): Extension[] {
  const lower = path.toLowerCase();
  if (lower.endsWith('.rs')) return [rust()];
  if (lower.endsWith('.ts') || lower.endsWith('.tsx')) return [javascript({ typescript: true, jsx: lower.endsWith('.tsx') })];
  if (lower.endsWith('.js') || lower.endsWith('.jsx') || lower.endsWith('.mjs') || lower.endsWith('.cjs')) {
    return [javascript({ jsx: lower.endsWith('.jsx') })];
  }
  if (lower.endsWith('.py')) return [python()];
  if (lower.endsWith('.json')) return [json()];
  if (lower.endsWith('.css')) return [css()];
  if (lower.endsWith('.html')) return [html()];
  if (lower.endsWith('.md')) return [markdown()];
  return [];
}

export function CodeEditor({
  path,
  value,
  onChange,
  onSave,
}: {
  path: string;
  value: string;
  onChange: (next: string) => void;
  onSave: () => void;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const onChangeRef = useRef(onChange);
  const onSaveRef = useRef(onSave);
  useEffect(() => { onChangeRef.current = onChange; }, [onChange]);
  useEffect(() => { onSaveRef.current = onSave; }, [onSave]);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const isDark = typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches;

    const state = EditorState.create({
      doc: value,
      extensions: [
        lineNumbers(),
        highlightActiveLineGutter(),
        foldGutter(),
        drawSelection(),
        highlightActiveLine(),
        indentOnInput(),
        bracketMatching(),
        closeBrackets(),
        highlightSelectionMatches(),
        history(),
        syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
        ...(isDark ? [oneDark] : []),
        ...languageExtension(path),
        keymap.of([
          {
            key: 'Mod-s',
            preventDefault: true,
            run: () => { onSaveRef.current(); return true; },
          },
          indentWithTab,
          ...closeBracketsKeymap,
          ...defaultKeymap,
          ...searchKeymap,
          ...historyKeymap,
          ...foldKeymap,
        ]),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            onChangeRef.current(update.state.doc.toString());
          }
        }),
        EditorView.theme({
          '&': { height: '100%', fontSize: '12.5px' },
          '.cm-scroller': {
            overflow: 'auto',
            fontFamily: "ui-monospace, 'Cascadia Mono', 'SF Mono', Menlo, Consolas, monospace",
          },
        }),
      ],
    });

    const view = new EditorView({ state, parent: host });
    return () => { view.destroy(); };
    // Recreate editor state only when switching active file path.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path]);

  return <div className="ide-editor" ref={hostRef} />;
}
