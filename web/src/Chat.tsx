// Full-width group chat: scales cleanly from 2 to 12+ models using @handle + model badge + timestamp
// instead of wide multi-column shape gutters. Click a line for its detail.
import { useEffect, useLayoutEffect, useMemo, useRef, type MouseEvent } from 'react';
import { agentNames, nameOf, roleNames, send, timeLabel, type Message, type Snapshot } from './api';

const MAX = 140;

export function Chat({ snap, onOpen, composerRef, draft, setDraft, error, setError, busy, setBusy }: {
  snap: Snapshot;
  onOpen: (m: Message, el: Element, pointer: boolean) => void;
  composerRef: React.RefObject<HTMLTextAreaElement | null>;
  draft: string;
  setDraft: (updater: string | ((cur: string) => string)) => void;
  error: string | null;
  setError: (err: string | null) => void;
  busy: boolean;
  setBusy: (b: boolean) => void;
}) {
  const log = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const me = snap.me;
  const rows = useMemo(() => snap.messages.filter((m) => !(m.kind === 'status' && m.from !== 'trio')), [snap.messages]);

  const newest = rows.length ? `${rows[rows.length - 1].id}@${rows[rows.length - 1].at}` : '';
  useLayoutEffect(() => {
    const el = log.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [newest]);
  useEffect(() => {
    const el = log.current;
    if (!el) return;
    const on = () => { stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40; };
    el.addEventListener('scroll', on, { passive: true });
    return () => el.removeEventListener('scroll', on);
  }, []);

  const submit = async () => {
    const value = draft.trim();
    if (!value || busy) return;
    setBusy(true);
    setError(null);
    try {
      const err = await send(snap.token, value);
      if (err) setError(err);
      else {
        setDraft((cur) => (cur.trim() === value ? '' : cur));
        stick.current = true;
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const mention = (who: string) => {
    setDraft((d) => (d.includes(`@${who}`) ? d : `@${who} ${d}`.trimEnd() + ' '));
    composerRef.current?.focus();
  };
  const open = (m: Message) => (e: MouseEvent<HTMLButtonElement>) => onOpen(m, e.currentTarget, e.detail > 0);

  return (
    <div className="chat">
      <div className="log" ref={log} aria-live="polite">
        {rows.length === 0 && <p className="empty">Nothing yet. Say something, or type <code>trio</code> in a Claude Code or Codex session in this folder.</p>}
        {rows.map((m, i) => {
          const modelTag = m.from !== me ? snap.agents[m.from]?.model : undefined;
          if (m.kind !== 'message' || m.from === 'trio') {
            return (
              <div key={m.id} className="msg-flat sys">
                <div className="txt">{!m.summary.toLowerCase().startsWith(m.from) && <b>{nameOf(m.from, me)} </b>}{m.summary} · {timeLabel(m.at)}</div>
              </div>
            );
          }
          const prev = rows[i - 1];
          const head = !prev || prev.from !== m.from || prev.kind !== 'message' || prev.at.slice(0, 15) !== m.at.slice(0, 15);
          return (
            <div key={m.id} className={`msg-flat msg ${head ? 'head' : ''} ${m.from === me ? 'mine' : ''}`}>
              <div>
                {head && (
                  <div className="hdr">
                    <b>{nameOf(m.from, me)}</b>
                    {modelTag && <span className="msg-model">{modelTag}</span>}
                    <time>{timeLabel(m.at)}</time>
                  </div>
                )}
                <button className="body" data-morph={m.id} onClick={open(m)} aria-label={`${nameOf(m.from, me)}: ${m.summary}. Open detail`}>
                  {m.summary}
                  {(m.items?.length ?? 0) > 0 && <span className="chips">{m.items!.slice(0, 4).map((it) => <span key={it} className="chip">{it}</span>)}</span>}
                  {m.has_detail && <span className="more">more ›</span>}
                </button>
              </div>
            </div>
          );
        })}
      </div>

      <div className="composer">
        <div className="composer-in">
          <div className="tools">
            {[...new Set([...agentNames(), ...roleNames(), 'all'])].map((w) => (
              <button key={w} onClick={() => mention(w)} title={`Mention ${nameOf(w, me)}`}>@{w}</button>
            ))}
            <span className={`count ${draft.length > MAX ? 'over' : ''}`}>
              {draft.length > MAX ? 'long: the first sentence becomes the line, the rest its detail' : `${draft.length}/${MAX}`}
            </span>
          </div>
          <div className="box">
            <textarea
              ref={composerRef}
              rows={1}
              value={draft}
              placeholder="Message the room   ( / to focus, Enter to send, Shift+Enter for a new line )"
              aria-label="Message"
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); submit(); }
                if (e.key === 'Escape') { e.stopPropagation(); (e.target as HTMLTextAreaElement).blur(); }
              }}
            />
            <button className="send" onClick={submit} disabled={!draft.trim() || busy}>Send</button>
          </div>
          {error && <div className="error" role="alert">{error}</div>}
        </div>
      </div>
    </div>
  );
}
