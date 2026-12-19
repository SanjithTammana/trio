import { useEffect, useRef } from 'react';
import { EditorState, type Extension } from '@codemirror/state';
import {
  EditorView,
  drawSelection,
  highlightActiveLine,
  highlightActiveLineGutter,
  hoverTooltip,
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
import { autocompletion, closeBrackets, closeBracketsKeymap, type CompletionContext } from '@codemirror/autocomplete';
import { setDiagnostics, type Diagnostic } from '@codemirror/lint';
import { oneDark } from '@codemirror/theme-one-dark';
import { rust } from '@codemirror/lang-rust';
import { javascript } from '@codemirror/lang-javascript';
import { python } from '@codemirror/lang-python';
import { json } from '@codemirror/lang-json';
import { css } from '@codemirror/lang-css';
import { html } from '@codemirror/lang-html';
import { markdown } from '@codemirror/lang-markdown';
import type { LspConnection, LspDiagnostic } from '../lspClient';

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

function posToLineChar(view: EditorView, pos: number): { line: number; character: number } {
  const line = view.state.doc.lineAt(pos);
  return { line: line.number - 1, character: pos - line.from };
}

function toCmDiagnostics(view: EditorView, items: LspDiagnostic[]): Diagnostic[] {
  const doc = view.state.doc;
  const maxLine = doc.lines;
  return items.map((d) => {
    const startLineNum = Math.min(Math.max(1, d.line + 1), maxLine);
    const startLine = doc.line(startLineNum);
    const from = Math.min(startLine.from + d.character, startLine.to);
    const endLineNum = Math.min(Math.max(startLineNum, d.endLine + 1), maxLine);
    const endLine = doc.line(endLineNum);
    const rawTo = Math.min(endLine.from + d.endCharacter, endLine.to);
    const to = Math.max(from, rawTo);
    const severity = d.severity === 'error' ? 'error' : d.severity === 'warning' ? 'warning' : 'info';
    return { from, to, severity, message: d.message, source: d.source };
  });
}

export function CodeEditor({
  path,
  value,
  onChange,
  onSave,
  lsp,
  diagnostics,
  jumpToLine,
  onNavigate,
  onSendSelection,
  keymapPreset,
}: {
  path: string;
  value: string;
  onChange: (next: string) => void;
  onSave: () => void;
  lsp?: LspConnection | null;
  diagnostics?: LspDiagnostic[];
  jumpToLine?: { line: number; col?: number; seq: number } | null;
  onNavigate?: (relPath: string, line: number) => void;
  onSendSelection?: (payload: { path: string; startLine: number; endLine: number; snippet: string }) => void;
  keymapPreset?: 'vscode' | 'jetbrains';
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const onChangeRef = useRef(onChange);
  const onSaveRef = useRef(onSave);
  const lspRef = useRef(lsp ?? null);
  const onNavRef = useRef(onNavigate);
  const onSendSelRef = useRef(onSendSelection);
  const syncTimerRef = useRef<number | null>(null);

  useEffect(() => { onChangeRef.current = onChange; }, [onChange]);
  useEffect(() => { onSaveRef.current = onSave; }, [onSave]);
  useEffect(() => { lspRef.current = lsp ?? null; }, [lsp]);
  useEffect(() => { onNavRef.current = onNavigate; }, [onNavigate]);
  useEffect(() => { onSendSelRef.current = onSendSelection; }, [onSendSelection]);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const isDark = typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches;

    const lspComplete = async (ctx: CompletionContext) => {
      const conn = lspRef.current;
      if (!conn) return null;
      const word = ctx.matchBefore(/[\w.$]*/);
      if (!ctx.explicit && (!word || word.from === word.to)) return null;
      const line = ctx.state.doc.lineAt(ctx.pos);
      const items = await conn.completion(path, line.number - 1, ctx.pos - line.from);
      if (items.length === 0) return null;
      return {
        from: word ? word.from : ctx.pos,
        options: items.map((it) => ({ label: it.label, detail: it.detail })),
      };
    };

    const lspHover = hoverTooltip(async (view, pos) => {
      const conn = lspRef.current;
      if (!conn) return null;
      const { line, character } = posToLineChar(view, pos);
      const text = await conn.hover(path, line, character);
      if (!text) return null;
      return {
        pos,
        above: true,
        create: () => {
          const dom = document.createElement('div');
          dom.className = 'cm-lsp-hover';
          dom.textContent = text;
          return { dom };
        },
      };
    });

    const triggerDef = async (view: EditorView, pos?: number) => {
      const conn = lspRef.current;
      const nav = onNavRef.current;
      if (!conn || !nav) return false;
      const targetPos = pos ?? view.state.selection.main.head;
      const { line, character } = posToLineChar(view, targetPos);
      const loc = await conn.definition(path, line, character);
      if (loc) {
        nav(loc.path, loc.line);
        return true;
      }
      return false;
    };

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
        autocompletion({ override: [lspComplete] }),
        lspHover,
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
          {
            key: 'F12',
            preventDefault: true,
            run: (view) => { void triggerDef(view); return true; },
          },
          ...(keymapPreset === 'jetbrains'
            ? [{
                key: 'Mod-b',
                preventDefault: true,
                run: (view: EditorView) => { void triggerDef(view); return true; },
              }]
            : []),
          {
            key: 'Mod-Shift-l',
            preventDefault: true,
            run: (view) => {
              const sendSel = onSendSelRef.current;
              if (!sendSel) return false;
              const sel = view.state.selection.main;
              const startLine = view.state.doc.lineAt(sel.from).number;
              const endLine = view.state.doc.lineAt(sel.to).number;
              const snippet = (sel.empty
                ? view.state.doc.line(startLine).text
                : view.state.sliceDoc(sel.from, sel.to)
              ).slice(0, 600);
              sendSel({ path, startLine, endLine, snippet });
              return true;
            },
          },
          indentWithTab,
          ...closeBracketsKeymap,
          ...defaultKeymap,
          ...searchKeymap,
          ...historyKeymap,
          ...foldKeymap,
        ]),
        EditorView.domEventHandlers({
          click: (event, view) => {
            if (!(event.ctrlKey || event.metaKey)) return false;
            const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
            if (pos === null) return false;
            void triggerDef(view, pos);
            return false;
          },
        }),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            const next = update.state.doc.toString();
            onChangeRef.current(next);
            const conn = lspRef.current;
            if (conn) {
              if (syncTimerRef.current !== null) window.clearTimeout(syncTimerRef.current);
              syncTimerRef.current = window.setTimeout(() => {
                void conn.didOpenOrChange(path, next);
              }, 250);
            }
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
    viewRef.current = view;
    if (lspRef.current) {
      void lspRef.current.didOpenOrChange(path, value);
    }

    return () => {
      if (syncTimerRef.current !== null) {
        window.clearTimeout(syncTimerRef.current);
        syncTimerRef.current = null;
      }
      viewRef.current = null;
      view.destroy();
    };
    // Recreate editor state only when switching active file path.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path]);

  useEffect(() => {
    if (lsp) {
      void lsp.didOpenOrChange(path, value);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lsp, path]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view || !diagnostics) return;
    view.dispatch(setDiagnostics(view.state, toCmDiagnostics(view, diagnostics)));
  }, [diagnostics, path]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view || !jumpToLine) return;
    const lineNum = Math.min(Math.max(1, jumpToLine.line + 1), view.state.doc.lines);
    const lineInfo = view.state.doc.line(lineNum);
    const anchor = Math.min(lineInfo.from + (jumpToLine.col ?? 0), lineInfo.to);
    view.dispatch({
      selection: { anchor },
      effects: EditorView.scrollIntoView(anchor, { y: 'center' }),
    });
    view.focus();
  }, [jumpToLine]);

  return <div className="ide-editor" ref={hostRef} />;
}
