// Shell: island top bar (presence + wake budget, expands in place), Chat or Map, and one detail
// panel that morphs out of whatever was clicked and collapses back into it.
// Keys: / composer, c chat, g map, esc close.
import { useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Chat } from './Chat';
import { Graph, type Pick } from './Graph';
import { Sidebar } from './components/Sidebar';
import { SetupPage } from './pages/SetupPage';
import { FilesPage } from './pages/FilesPage';
import { ToolsPage } from './pages/ToolsPage';
import { MetricsPage } from './pages/MetricsPage';
import { HygienePage } from './pages/HygienePage';
import { SettingsPage } from './pages/SettingsPage';
import { PAGE_ROUTES, parseHash, viewLabel, type AppView, type NavView } from './pages/routes';
import { Markdown } from './Detail';
import { State, Who } from './glyph';
import { morph, unmorph } from './motion';
import { STATE_LABEL, components, steer, fetchConfig, fetchDetail, nameOf, setPaused, timeLabel, useSnapshot, type Message, type Snapshot } from './api';

type Panel = { kind: 'message'; m: Message; key: string } | (Pick & { key: string }) | null;
type View = AppView;

const keyOf = (p: Pick) => `${p.kind === 'component' ? 'c' : p.kind === 'branch' ? 'b' : 'i'}:${p.id}`;

export default function App() {
  const snap = useSnapshot();
  const [view, setView] = useState<View>(parseHash);
  const [panel, setPanel] = useState<Panel>(null);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [ideFile, setIdeFile] = useState<string | undefined>(undefined);
  const [terminalRunCmd, setTerminalRunCmd] = useState<{ cmd: string; seq: number } | null>(null);
  const [ecoMode, setEcoMode] = useState(false);
  const [sendError, setSendError] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [sbCollapsed, setSbCollapsed] = useState(() =>
    typeof window !== 'undefined' ? window.innerWidth <= 760 : false,
  );
  const composer = useRef<HTMLTextAreaElement>(null);
  const panelRef = useRef<Panel>(null);
  useEffect(() => { panelRef.current = panel; }, [panel]);

  useEffect(() => { history.replaceState(null, '', `#${view}`); }, [view]);
  useEffect(() => {
    const on = () => setView(parseHash());
    window.addEventListener('hashchange', on);
    return () => window.removeEventListener('hashchange', on);
  }, []);

  const open = (next: Panel, el: Element | null, pointer: boolean) => morph(el, pointer, () => flushSync(() => setPanel(next)));
  const close = (pointer: boolean) => {
    const p = panelRef.current;
    if (!p) return;
    unmorph(`[data-morph="${CSS.escape(p.key)}"]`, pointer, () => flushSync(() => setPanel(null)));
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      const typing = t.tagName === 'TEXTAREA' || t.tagName === 'INPUT' || t.isContentEditable;
      if (e.key === 'Escape') {
        if (window.innerWidth <= 760 && !sbCollapsed) setSbCollapsed(true);
        else if (panelRef.current) close(false);
        return;
      }
      if (typing || e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === '/') { e.preventDefault(); setView('chat'); requestAnimationFrame(() => composer.current?.focus()); }
      else {
        const hit = PAGE_ROUTES.find((r) => r.shortcut === e.key);
        if (hit) setView(hit.id);
      }
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [sbCollapsed]);

  useEffect(() => {
    if (!snap?.room) return;
    let alive = true;
    fetchConfig().then((c) => { if (alive) setEcoMode(Boolean(c.eco_mode)); }).catch(() => {});
    return () => { alive = false; };
  }, [snap?.room]);

  const maxCtxUsed = snap
    ? Object.values(snap.usage ?? {}).reduce((best, u) => {
        const wMax = (u.windows ?? []).reduce((m, w) => Math.max(m, w.used ?? 0), 0);
        return Math.max(best, wMax);
      }, 0)
    : 0;

  if (view === 'setup' || view === 'home') {
    return <SetupPage initialMode={view} onDone={() => setView('chat')} />;
  }
  if (!snap) return <div className="boot">connecting…</div>;
  const me = snap.me;
  const navView: NavView = view;
  const showPanel = Boolean(panel && (navView === 'chat' || navView === 'map'));

  return (
    <div className={`workspace ${sbCollapsed ? 'sb-collapsed' : ''}`}>
      <Sidebar
        snap={snap}
        view={navView}
        onSelect={(v) => setView(v)}
        collapsed={sbCollapsed}
        onCloseMobile={() => { if (window.innerWidth <= 760) setSbCollapsed(true); }}
      />
      <div className="main-col">
        <header className="top-slim">
          <div className="top-slim-left">
            <button
              type="button"
              className="sb-toggle"
              aria-label={sbCollapsed ? 'Show sidebar' : 'Hide sidebar'}
              aria-expanded={!sbCollapsed}
              onClick={() => setSbCollapsed((v) => !v)}
            >
              {sbCollapsed ? '»' : '«'}
            </button>
            <span className="top-crumb">{viewLabel(navView)}</span>
          </div>
          <div className="top-slim-right">
            {ecoMode && (
              <button type="button" className="top-pill" title="Eco Mode enabled (routing advice active)" onClick={() => setView('settings')}>
                eco
              </button>
            )}
            {maxCtxUsed > 0 && (
              <button
                type="button"
                className={`top-pill ${maxCtxUsed >= 0.75 ? 'paused' : ''}`}
                title="Peak context / limit window usage — click for Metrics"
                onClick={() => setView('metrics')}
              >
                ctx {Math.round(maxCtxUsed * 100)}%
              </button>
            )}
            <button
              type="button"
              className={`top-pill ${snap.paused ? 'paused' : ''}`}
              title={`Agent-to-agent turns used (${snap.hop}/${snap.budget}) before Trio pauses for you. Resets whenever you send a message. Click to pause/resume.`}
              onClick={() => void setPaused(snap.token, !snap.paused)}
            >
              {snap.paused ? 'paused' : `${snap.hop}/${snap.budget} hops`}
            </button>
            {!!snap.gates?.length && (
              <span className="top-pill paused">{snap.gates.length} gate</span>
            )}
          </div>
        </header>

        <main id="main-view" className={`main ${showPanel ? 'with-panel' : ''}`}>
          {navView === 'chat' ? (
            <Chat
              snap={snap}
              composerRef={composer}
              draft={drafts[snap.room] ?? ''}
              setDraft={(updater) => setDrafts((prev) => {
                const cur = prev[snap.room] ?? '';
                const next = typeof updater === 'function' ? updater(cur) : updater;
                return { ...prev, [snap.room]: next };
              })}
              error={sendError}
              setError={setSendError}
              busy={sending}
              setBusy={setSending}
              onOpen={(m, el, pointer) => open({ kind: 'message', m, key: m.id }, el, pointer)}
            />
          ) : navView === 'map' ? (
            <Graph
              snap={snap}
              selected={panel && panel.kind !== 'message' ? panel.key : null}
              onSelect={(p, el, pointer) => open({ ...p, key: keyOf(p) }, el, pointer)}
              onOpenFile={(rel) => { setIdeFile(rel); setView('files'); }}
            />
          ) : navView === 'files' ? (
            <FilesPage
              room={snap.room}
              token={snap.token}
              initialFile={ideFile}
              initialRunCmd={terminalRunCmd}
              onSendToChat={(text) => {
                setDrafts((prev) => ({
                  ...prev,
                  [snap.room]: `${prev[snap.room] ? prev[snap.room] + ' ' : ''}${text}`,
                }));
                setView('chat');
                requestAnimationFrame(() => composer.current?.focus());
              }}
            />
          ) : navView === 'tools' ? (
            <ToolsPage
              room={snap.room}
              token={snap.token}
              onInstallInTerminal={(cmd) => {
                setTerminalRunCmd((p) => ({ cmd, seq: (p?.seq ?? 0) + 1 }));
                setView('files');
              }}
            />
          ) : navView === 'metrics' ? (
            <MetricsPage room={snap.room} />
          ) : navView === 'hygiene' ? (
            <HygienePage room={snap.room} />
          ) : (
            <SettingsPage room={snap.room} token={snap.token} />
          )}
          {showPanel && panel && (
            <aside className="panel" aria-label="Details">
              <button className="close" onClick={(e) => close(e.detail > 0)} aria-label="Close (Esc)">×</button>
              <PanelBody snap={snap} panel={panel} me={me} go={(p) => setPanel({ ...p, key: keyOf(p) })} openMessage={(m) => setPanel({ kind: 'message', m, key: m.id })} />
            </aside>
          )}
        </main>
      </div>
    </div>
  );
}

function PanelBody({ snap, panel, me, go, openMessage }: {
  snap: Snapshot; panel: NonNullable<Panel>; me: string;
  go: (p: Pick) => void; openMessage: (m: Message) => void;
}) {
  const [loaded, setLoaded] = useState<{ id: string; text: string } | null>(null);
  const msgId = panel.kind === 'message' && panel.m.has_detail ? panel.m.id : null;
  useEffect(() => {
    if (!msgId) return;
    let live = true;
    fetchDetail(msgId).then((text) => { if (live) setLoaded({ id: msgId, text }); });
    return () => { live = false; };
  }, [msgId]);
  const detail = loaded && loaded.id === msgId ? loaded.text : null;

  const touches = snap.graph.touches ?? {};
  const merged = new Set(snap.graph.merged ?? []);
  const openStep = (eventId: string) => {
    const m = snap.messages.find((x) => x.id === eventId);
    if (m) openMessage(m);
  };

  if (panel.kind === 'message') {
    const m = panel.m;
    return (
      <>
        <div className="eyebrow"><Who who={m.from} me={me} />{nameOf(m.from, me)} · {timeLabel(m.at)}{(m.mentions?.length ?? 0) > 0 && <> · to {m.mentions!.map((w) => nameOf(w, me)).join(', ')}</>}</div>
        <h3>{m.summary}</h3>
        {(m.items?.length ?? 0) > 0 && (
          <div className="chips" style={{ marginBottom: 12 }}>{m.items!.map((it) => <button key={it} className="chip" onClick={() => go({ kind: 'item', id: it })}>{it}</button>)}</div>
        )}
        {m.has_detail ? (detail === null ? <p className="muted">loading…</p> : <Markdown text={detail} />) : <p className="muted">No more detail.</p>}
      </>
    );
  }

  if (panel.kind === 'component') {
    const branches = (snap.graph.items.filter((n) => n.kind === 'branch' && !merged.has(n.id))).map((n) => n.id);
    const c = components(touches, branches).get(panel.id);
    if (!c) return <p className="muted">No open branch changes {panel.id} now.</p>;
    const max = Math.max(...c.branches.map((b) => b.lines), 1);
    return (
      <>
        <div className="eyebrow"><State state="component" hot={c.hot} />{c.hot ? 'hot spot' : 'component'}</div>
        <h3><span className="mono">{c.part}</span></h3>
        <p className="lede">
          {c.lines} lines in {c.files} file{c.files === 1 ? '' : 's'} across {c.branches.length} open branch{c.branches.length === 1 ? '' : 'es'}.
          {c.hot && ' More than one open branch changes it, so whichever merges second may conflict.'}
        </p>
        <div className="section">Branches</div>
        <div className="bars">
          {c.branches.sort((a, b) => b.lines - a.lines).map((b) => (
            <button key={b.branch} className={`bar ${c.hot ? 'hot' : ''}`} onClick={() => go({ kind: 'branch', id: b.branch })}>
              <span className="lbl">{b.branch}</span><span className="n">{b.lines} · {b.files}f</span>
              <span className="fill"><i style={{ width: `${(b.lines / max) * 100}%` }} /></span>
            </button>
          ))}
        </div>
      </>
    );
  }

  const n = snap.graph.items.find((x) => x.id === panel.id);
  if (!n) return <p className="muted">{panel.id} is outside the current window.</p>;
  const isBranch = n.kind === 'branch';
  const linked = snap.graph.edges.filter((e) => e.kind === 'implements' && (isBranch ? e.from === n.id : e.to === n.id)).map((e) => (isBranch ? e.to : e.from));
  const ts = touches[n.id] ?? [];
  const max = Math.max(...ts.map((t) => t.lines), 1);
  const hotParts = new Set([...components(touches, snap.graph.items.filter((x) => x.kind === 'branch' && !merged.has(x.id)).map((x) => x.id)).values()].filter((c) => c.hot).map((c) => c.part));
  const state = isBranch && merged.has(n.id) ? 'merged' : n.state;
  const titled = n.kind === 'item' && !!n.summary;
  return (
    <>
      {/* An item leads with what it is; its id (XF29, P0a) is a tag. A branch name is its title. */}
      <div className="eyebrow">{titled && <><span className="id-tag mono">{n.id}</span>{' '}</>}<State state={state} />{STATE_LABEL[state] ?? state} · <Who who={n.lane} me={me} />{nameOf(n.lane, me)} · {n.touches} update{n.touches === 1 ? '' : 's'}</div>
      <h3>{titled ? n.summary : <span className="mono">{n.id}</span>}</h3>
      {!titled && n.summary && <p className="lede">{n.summary}</p>}
      {n.work && <p className="work-story">{n.work.story}</p>}
      {n.kind === 'item' && <Steer key={n.id} id={n.id} snap={snap} />}
      {linked.length > 0 && (
        <>
          <div className="section">{isBranch ? 'Implements' : 'Branches'}</div>
          <div className="chips">{linked.map((id) => <button key={id} className="chip" onClick={() => go({ kind: isBranch ? 'item' : 'branch', id })}>{id}</button>)}</div>
        </>
      )}
      {isBranch && ts.length > 0 && (
        <>
          <div className="section">Changes since merge-base</div>
          <div className="bars">
            {ts.map((t) => (
              <button key={t.part} className={`bar ${hotParts.has(t.part) ? 'hot' : ''}`} onClick={() => go({ kind: 'component', id: t.part })}>
                <span className="lbl">{hotParts.has(t.part) && <State state="component" hot />}{t.part}</span><span className="n">{t.lines} · {t.files}f</span>
                <span className="fill"><i style={{ width: `${(t.lines / max) * 100}%` }} /></span>
              </button>
            ))}
          </div>
        </>
      )}
      <div className="section">{n.work ? 'Steps' : 'Story'}</div>
      <ol className="story">
        {n.steps.slice().reverse().map((s, i) => (
          <li key={`${s.event}-${i}`}>
            <Who who={s.who} me={me} />
            <button className="step" onClick={() => openStep(s.event)}>
              <span className="step-what">{s.what}</span>
              <span className="step-meta">{nameOf(s.who, me)} · {timeLabel(s.at)}</span>
            </button>
          </li>
        ))}
      </ol>
    </>
  );
}

function Steer({ id, snap }: { id: string; snap: Snapshot }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [note, setNote] = useState('');
  const key = id.toLowerCase();
  const held = (snap.holds ?? []).some((h) => h.toLowerCase() === key);
  const notes = (snap.constraints ?? []).find((c) => c.item.toLowerCase() === key)?.notes ?? [];
  const act = async (verb: 'hold' | 'resume' | 'constrain' | 'clear', text?: string) => {
    setBusy(true);
    try {
      const e = await steer(snap.token, verb, id, text);
      setError(e ?? '');
      if (!e && verb === 'constrain') setNote('');
    } catch (e) {
      setError(String((e as Error).message));
    } finally {
      setBusy(false);
    }
  };
  const add = () => {
    if (!note.trim()) return setError('Write the note first');
    if (note.trim().length > 500) return setError('A note is at most 500 characters');
    act('constrain', note.trim());
  };
  return (
    <div className="steer">
      <div className="section">Steer</div>
      <div className="steer-row">
        <button disabled={busy} aria-pressed={held} onClick={() => act(held ? 'resume' : 'hold')}>{held ? 'Resume' : 'Hold'}</button>
        <span className="muted">{held ? 'On hold: no agent is woken for it.' : 'Agents are woken for it as usual.'}</span>
      </div>
      {notes.length > 0 && (
        <ul className="notes">{notes.map((t) => <li key={t}>{t}</li>)}</ul>
      )}
      <div className="steer-row">
        <input aria-label={`A note for ${id}`} placeholder="Only touch src/parse.rs" value={note} disabled={busy} onChange={(e) => { setNote(e.target.value); setError(''); }} onKeyDown={(e) => e.key === 'Enter' && add()} />
        <button disabled={busy} onClick={add}>Add note</button>
        {notes.length > 0 && <button disabled={busy} onClick={() => act('clear')}>Clear notes</button>}
      </div>
      {error && <p className="err" role="alert">{error}</p>}
    </div>
  );
}
