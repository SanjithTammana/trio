import { useEffect, useMemo, useRef, useState } from 'react';
import { EditorState } from '@codemirror/state';
import { EditorView, lineNumbers } from '@codemirror/view';
import { MergeView, unifiedMergeView } from '@codemirror/merge';
import { oneDark } from '@codemirror/theme-one-dark';
import { agentNames, send, type DiffFileEntry } from '../api';

export function DiffReviewPane({
  token,
  files,
  onSentNote,
}: {
  token: string;
  files: DiffFileEntry[];
  onSentNote?: (msg: string) => void;
}) {
  const [selectedPath, setSelectedPath] = useState(files[0]?.path ?? '');
  const [mode, setMode] = useState<'unified' | 'split'>('unified');
  const [noteAgent, setNoteAgent] = useState(() => agentNames()[0] ?? 'claude');
  const [noteRange, setNoteRange] = useState('1');
  const [noteText, setNoteText] = useState('');
  const [sending, setSending] = useState(false);
  const [feedback, setFeedback] = useState<string | null>(null);
  const hostRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!files.some((f) => f.path === selectedPath)) {
      setSelectedPath(files[0]?.path ?? '');
    }
  }, [files, selectedPath]);

  const active = useMemo(
    () => files.find((f) => f.path === selectedPath) ?? files[0] ?? null,
    [files, selectedPath],
  );

  useEffect(() => {
    const host = hostRef.current;
    if (!host || !active) return;
    host.innerHTML = '';
    const isDark = typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches;
    const baseExts = [
      lineNumbers(),
      EditorView.editable.of(false),
      EditorState.readOnly.of(true),
      ...(isDark ? [oneDark] : []),
      EditorView.theme({
        '&': { fontSize: '12px', height: '100%' },
        '.cm-scroller': {
          overflow: 'auto',
          fontFamily: "ui-monospace, 'Cascadia Mono', 'SF Mono', Menlo, Consolas, monospace",
        },
      }),
    ];

    if (mode === 'split') {
      const mv = new MergeView({
        a: { doc: active.base, extensions: baseExts },
        b: { doc: active.modified, extensions: baseExts },
        parent: host,
      });
      return () => { mv.destroy(); };
    }

    const view = new EditorView({
      state: EditorState.create({
        doc: active.modified,
        extensions: [
          ...baseExts,
          unifiedMergeView({ original: active.base, mergeControls: false }),
        ],
      }),
      parent: host,
    });
    return () => { view.destroy(); };
  }, [active, mode]);

  const submitNote = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!active || !noteText.trim() || sending) return;
    setSending(true);
    setFeedback(null);
    const range = noteRange.trim() ? `:L${noteRange.trim()}` : '';
    const msg = `@${noteAgent} review ${active.path}${range} — ${noteText.trim()}`;
    try {
      const err = await send(token, msg);
      if (err) {
        setFeedback(err);
      } else {
        setNoteText('');
        const ok = `Sent review note to @${noteAgent} for ${active.path}${range}.`;
        setFeedback(ok);
        onSentNote?.(ok);
      }
    } catch (err) {
      setFeedback(err instanceof Error ? err.message : String(err));
    } finally {
      setSending(false);
    }
  };

  if (files.length === 0) {
    return <p className="harness-muted">Clean working tree — no changed source files to review.</p>;
  }

  return (
    <div className="diff-review-wrap">
      <div className="diff-review-head">
        <select
          value={active?.path ?? ''}
          onChange={(e) => setSelectedPath(e.target.value)}
          aria-label="Changed file"
        >
          {files.map((f) => (
            <option key={f.path} value={f.path}>
              [{f.status}] {f.path} (+{f.added}/-{f.removed})
            </option>
          ))}
        </select>
        <div className="diff-mode-toggle" role="group" aria-label="Diff view mode">
          <button type="button" className={mode === 'unified' ? 'on' : ''} onClick={() => setMode('unified')}>
            Unified
          </button>
          <button type="button" className={mode === 'split' ? 'on' : ''} onClick={() => setMode('split')}>
            Side-by-Side
          </button>
        </div>
      </div>

      <div className="diff-review-host" ref={hostRef} />

      <form className="diff-note-bar" onSubmit={(e) => void submitNote(e)}>
        <select value={noteAgent} onChange={(e) => setNoteAgent(e.target.value)} aria-label="Target agent">
          {agentNames().map((a) => (
            <option key={a} value={a}>@{a}</option>
          ))}
        </select>
        <input
          type="text"
          className="diff-note-range"
          value={noteRange}
          onChange={(e) => setNoteRange(e.target.value)}
          placeholder="Lines (e.g. 12-24)"
          aria-label="Line range"
        />
        <input
          type="text"
          className="diff-note-text"
          value={noteText}
          onChange={(e) => setNoteText(e.target.value)}
          placeholder="Inline code note to send back to agent…"
          aria-label="Review note"
        />
        <button type="submit" className="harness-btn" disabled={sending || !noteText.trim()}>
          {sending ? 'Sending…' : 'Send note'}
        </button>
      </form>
      {feedback && <p className="harness-muted" style={{ margin: '2px 0 0' }} role="status">{feedback}</p>}
    </div>
  );
}
