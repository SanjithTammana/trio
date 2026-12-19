// Shell: island top bar (presence + wake budget, expands in place), Chat or Map, and one detail
// panel that morphs out of whatever was clicked and collapses back into it.
// Keys: / composer, c chat, g map, esc close.
import { useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Chat } from './Chat';
import { Graph, type Pick } from './Graph';
import { Harness } from './Harness';
import { Setup } from './Setup';
import { isNative, nativeBridge } from './native-bridge';
import { Markdown } from './Detail';
import { State, Who } from './glyph';
import { morph, unmorph } from './motion';
import { STATE_LABEL, components, decideGate, liveLine, steer, fetchDetail, findModel, fetchModels, fetchRooms, hhmm, openRoom, lanes, nameOf, setAgentModel, setPaused, timeLabel, usageSource, usageWhy, useSnapshot, type Catalogs, type Gate, type Message, type RoomSummary, type Snapshot, type Usage } from './api';

type Panel = { kind: 'message'; m: Message; key: string } | (Pick & { key: string }) | null;
type View = 'chat' | 'map' | 'harness' | 'setup' | 'home';

const parseHash = (): View =>
  location.hash === '#map'
    ? 'map'
    : location.hash === '#harness'
      ? 'harness'
      : location.hash === '#setup'
        ? 'setup'
        : location.hash === '#home'
          ? 'home'
          : 'chat';

const keyOf = (p: Pick) => `${p.kind === 'component' ? 'c' : p.kind === 'branch' ? 'b' : 'i'}:${p.id}`;

export default function App() {
  const snap = useSnapshot();
  const [view, setView] = useState<View>(parseHash);
  const [panel, setPanel] = useState<Panel>(null);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [sendError, setSendError] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [island, setIsland] = useState(false);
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
  const toggleIsland = (pointer: boolean) => {
    const doc = document as Document & { startViewTransition?: (cb: () => void) => unknown };
    const flip = () => flushSync(() => setIsland((v) => !v));
    if (pointer && doc.startViewTransition && !matchMedia('(prefers-reduced-motion: reduce)').matches) doc.startViewTransition(flip);
    else flip();
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      const typing = t.tagName === 'TEXTAREA' || t.tagName === 'INPUT' || t.isContentEditable;
      if (e.key === 'Escape') {
        if (island) setIsland(false);
        else if (panelRef.current) close(false);
        return;
      }
      if (typing || e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === '/') { e.preventDefault(); setView('chat'); requestAnimationFrame(() => composer.current?.focus()); }
      else if (e.key === 'g') setView('map');
      else if (e.key === 'h') setView('harness');
      else if (e.key === 'c') setView('chat');
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [island]);

  if (view === 'setup' || view === 'home') {
    return <Setup initialMode={view} onDone={() => setView('chat')} />;
  }
  if (!snap) return <div className="boot">connecting…</div>;
  const me = snap.me;

  return (
    <div className="app">
      <header className="top">
        <Projects room={snap.room} token={snap.token} />
        <div className="island-slot">
          <Island snap={snap} open={island} onToggle={toggleIsland} />
        </div>
        <nav
          className="views"
          role="tablist"
          aria-label="View"
          onKeyDown={(e) => {
            const order: View[] = ['chat', 'map', 'harness'];
            const idx = order.indexOf(view);
            if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
              e.preventDefault();
              const next = order[(idx + (e.key === 'ArrowRight' ? 1 : order.length - 1)) % order.length];
              setView(next);
              document.getElementById(`tab-${next}`)?.focus();
            }
          }}
        >
          <button id="tab-chat" role="tab" aria-selected={view === 'chat'} aria-controls="main-view" tabIndex={view === 'chat' ? 0 : -1} onClick={() => setView('chat')}>Chat<kbd>c</kbd></button>
          <button id="tab-map" role="tab" aria-selected={view === 'map'} aria-controls="main-view" tabIndex={view === 'map' ? 0 : -1} onClick={() => setView('map')}>Map<kbd>g</kbd></button>
          <button id="tab-harness" role="tab" aria-selected={view === 'harness'} aria-controls="main-view" tabIndex={view === 'harness' ? 0 : -1} onClick={() => setView('harness')}>Harness<kbd>h</kbd></button>
        </nav>
      </header>

      <main id="main-view" role="tabpanel" aria-labelledby={`tab-${view}`} className={`main ${panel && view !== 'harness' ? 'with-panel' : ''}`}>
        {view === 'chat' ? (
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
        ) : view === 'map' ? (
          <Graph snap={snap} selected={panel && panel.kind !== 'message' ? panel.key : null} onSelect={(p, el, pointer) => open({ ...p, key: keyOf(p) }, el, pointer)} />
        ) : (
          <Harness room={snap.room} token={snap.token} />
        )}
        {panel && view !== 'harness' && (
          <aside className="panel" aria-label="Details">
            <button className="close" onClick={(e) => close(e.detail > 0)} aria-label="Close (Esc)">×</button>
            <PanelBody snap={snap} panel={panel} me={me} go={(p) => setPanel({ ...p, key: keyOf(p) })} openMessage={(m) => setPanel({ kind: 'message', m, key: m.id })} />
          </aside>
        )}
      </main>
    </div>
  );
}

function Island({ snap, open, onToggle }: { snap: Snapshot; open: boolean; onToggle: (pointer: boolean) => void }) {
  const me = snap.me;
  const status = (w: string) => {
    const a = snap.agents[w];
    const now = snap.graph.now[w];
    if (a?.running || now?.running) {
      const counts = liveLine(a?.live);
      return { live: true, text: [now?.text || 'working…', counts].filter(Boolean).join(' · ') };
    }
    if (a?.attached) {
      const app = a.attached === 'codex' ? 'Codex' : a.attached === 'claude' ? 'Claude Code' : a.attached;
      return { live: false, text: `attached in ${app}${now?.text ? ` · ${now.text}` : ''}` };
    }
    if (w !== me && !a?.enabled) return { live: false, text: now?.text || 'not in the room' };
    return { live: false, text: now?.text || 'idle' };
  };
  const hop = snap.paused ? 'paused' : `${snap.hop}/${snap.budget}`;
  // The model lists load when the island opens; they change at most daily.
  const [cats, setCats] = useState<Catalogs | null>(null);
  useEffect(() => {
    if (!open || cats) return;
    fetchModels().then(setCats, () => setCats({}));
  }, [open, cats]);
  if (!open) {
    return (
      <button className="island" onClick={(e) => onToggle(e.detail > 0)} aria-expanded={false} aria-label="Room status">
        {lanes(me).map((w) => {
          const s = status(w);
          const u = snap.usage?.[w];
          return <span key={w} className={`who ${s.live ? 'live' : ''}`} title={`${nameOf(w, me)}: ${s.text}${u ? ` \u00b7 ${usageWhy(u)}` : ''}`}><Who who={w} me={me} /><span className="nm">{nameOf(w, me)}</span>{u && <Meter u={u} />}</span>;
        })}
        <span className="sep" />
        <span className={`hop ${snap.paused ? 'paused' : ''}`} title="Agent wakes used of the hop budget">{hop}</span>
        {!!snap.gates?.length && <span className="hop gates" title="Changes waiting for your approval">{snap.gates.length} to approve</span>}
      </button>
    );
  }
  return (
    <div className="island open" role="dialog" aria-label="Room status">
      {lanes(me).map((w) => {
        const s = status(w);
        return (
          <div key={w} className="row">
            <Who who={w} me={me} />
            <span className="nm">{nameOf(w, me)}</span>
            <span className="st">{s.text}{snap.graph.now[w]?.at ? ` · ${timeLabel(snap.graph.now[w].at)}` : ''}</span>
            {snap.agents[w]?.enabled && <ModelRow handle={w} snap={snap} cats={cats} />}
            {snap.usage?.[w] && <UsageRow u={snap.usage[w]} />}
          </div>
        );
      })}
      {snap.gates?.map((g) => <GateRow key={g.id} g={g} snap={snap} />)}
      <div className="actions">
        <span className="mono">{snap.paused ? 'agents will not wake each other' : `wakes ${snap.hop} of ${snap.budget}`}</span>
        <span style={{ display: 'flex', gap: 6 }}>
          <button className={snap.paused ? 'on' : ''} onClick={() => setPaused(snap.token, !snap.paused)}>{snap.paused ? 'Resume' : 'Pause'}</button>
          <button onClick={(e) => onToggle(e.detail > 0)} aria-label="Collapse">Done</button>
        </span>
      </div>
    </div>
  );
}

/** An agent's model and effort, changeable in place: the pick applies from its next wake and
 * is said in the chat. Without a cached list for its harness it is shown, not offered. */
function ModelRow({ handle, snap, cats }: { handle: string; snap: Snapshot; cats: Catalogs | null }) {
  const a = snap.agents[handle];
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const cat = a?.harness_id ? cats?.[a.harness_id] : undefined;
  // An exact id first; a pinned Claude name by its alias target, never the moving `default`
  // (the server matches the same way).
  const current = cat && a?.model ? findModel(cat.models, a.model) : undefined;
  const efforts = current?.efforts ?? [];
  const change = async (model?: string, effort?: string) => {
    setBusy(true);
    try {
      setError(await setAgentModel(snap.token, handle, model, effort));
    } catch (e) {
      setError(String((e as Error).message));
    } finally {
      setBusy(false);
    }
  };
  const writes = a?.mode && a.mode !== 'read' ? ` · ${a.mode}` : '';
  const label = `${a?.harness ?? ''}${a?.model ? ` · ${a.model}` : ''}${a?.effort ? ` · ${a.effort}` : ''}${writes}`;
  // Offered only when the wake has a --model Trio can replace (the server refuses otherwise).
  if (!cat || !a?.switchable) return <span className="model">{label}</span>;
  return (
    <span className="model">
      <span>{a.harness}</span>
      <select aria-label={`${nameOf(handle, snap.me)} model`} disabled={busy} value={current?.id ?? a.model ?? ''} onChange={(e) => e.target.value && change(e.target.value)}>
        {!current && <option value={a.model ?? ''}>{a.model ?? 'CLI default'}</option>}
        {cat.models.map((m) => <option key={m.id} value={m.id}>{m.label}</option>)}
      </select>
      {efforts.length > 0 && (
        <select aria-label={`${nameOf(handle, snap.me)} effort`} disabled={busy} value={a.effort ?? current?.default_effort ?? ''} onChange={(e) => change(undefined, e.target.value)}>
          {!a.effort && !current?.default_effort && <option value="">default</option>}
          {efforts.map((x) => <option key={x} value={x}>{x}</option>)}
        </select>
      )}
      {writes && <span>{writes.slice(3)}</span>}
      {error && <span className="err" role="alert">{error}</span>}
    </span>
  );
}

/** Steer one item: hold it (no agent is woken for it until resumed) and give it notes every
 * wake about it carries. Each change is a line in the room, so it shows in the chat too. */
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

/** A supervised agent's changes: Approve commits them on its branch, Reject leaves them for it
 * to revise. Nothing is merged or pushed either way. */
function GateRow({ g, snap }: { g: Gate; snap: Snapshot }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const decide = async (approve: boolean) => {
    setBusy(true);
    try {
      setError(await decideGate(snap.token, g, approve));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="row gate">
      <Who who={g.agent} me={snap.me} />
      <span className="nm">{g.item}</span>
      <span className="st">{nameOf(g.agent, snap.me)} changed {g.files} file{g.files === 1 ? '' : 's'} on {g.branch}: {g.summary}</span>
      <span className="model">
        <button disabled={busy} onClick={() => decide(true)}>Approve</button>
        <button disabled={busy} onClick={() => decide(false)}>Reject</button>
        {error && <span className="err" role="alert">{error}</span>}
      </span>
    </div>
  );
}

/** The room title opens a list of every room you have: what waits on you in each, what is in
 * flight, what is new since you last looked. Picking one opens it (starting its server). */
function Projects({ room, token }: { room: string; token: string }) {
  const [open, setOpen] = useState(false);
  const [rooms, setRooms] = useState<RoomSummary[] | null>(null);
  const [error, setError] = useState('');
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    let live = true;
    fetchRooms().then((r) => live && setRooms(r), (e) => { if (live) { setRooms([]); setError(String((e as Error).message)); } });
    const away = (e: MouseEvent) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    const esc = (e: KeyboardEvent) => { if (e.key === 'Escape') setOpen(false); };
    document.addEventListener('mousedown', away);
    document.addEventListener('keydown', esc);
    return () => { live = false; document.removeEventListener('mousedown', away); document.removeEventListener('keydown', esc); };
  }, [open]);
  const go = async (r: RoomSummary) => {
    if (r.current) return setOpen(false);
    setError('');
    try { window.location.href = await openRoom(token, r.path); } catch (e) { setError(String((e as Error).message)); }
  };
  return (
    <div className="projects" ref={box}>
      <button className="room-name" title="Your rooms" aria-expanded={open} onClick={() => setOpen((o) => !o)}>trio / <b>{room}</b><span className="caret" aria-hidden>▾</span></button>
      {open && (
        <div className="projects-menu" role="menu">
          {rooms === null && <p className="muted">Reading your rooms…</p>}
          {rooms?.map((r) => (
            <button key={r.path} role="menuitem" className={r.current ? 'on' : ''} onClick={() => go(r)} title={r.path}>
              <span className="pn"><b>{r.name}</b>{r.running && !r.current && <span className="dot" title="open now" />}</span>
              <span className="pm">
                {r.waiting_on_you > 0 && <span className="you">{r.waiting_on_you} waiting on you</span>}
                {r.in_flight > 0 && <span>{r.in_flight} in flight</span>}
                {r.new > 0 && !r.current && <span>{r.new} new</span>}
                {r.last && <span>{timeLabel(r.last)}</span>}
              </span>
            </button>
          ))}
          {error && <p className="err">{error}</p>}
          {isNative() && (
            <button
              role="menuitem"
              onClick={() => {
                setOpen(false);
                nativeBridge.openHome().then((r) => { window.location.href = r.url; }).catch(() => {});
              }}
            >
              <span className="pn"><b>Rooms &amp; Setup</b></span>
            </button>
          )}
          <p className="muted hint">Add one: <code>trio open &lt;folder&gt;</code>. Link more repos: <code>trio link &lt;room&gt; &lt;repo&gt;</code></p>
        </div>
      )}
    </div>
  );
}

/** The fullest limit window as a short bar: grey when fine, bright when low, carmine when out. */
function Meter({ u }: { u: Usage }) {
  const used = u.state === 'out' ? 100 : Math.max(0, ...u.windows.map((w) => w.used));
  return <span className={`meter ${u.state}`} aria-hidden="true"><span style={{ width: `${Math.min(100, used)}%` }} /></span>;
}

/** Expanded island: each window with its reset, today's spend, and what is held. */
function UsageRow({ u }: { u: Usage }) {
  const held = u.held ?? 0;
  return (
    <span className={`usage ${u.state}`} title={usageSource(u)}>
      {u.state !== 'ok' && <b>{usageWhy(u)}</b>}
      {u.windows.map((w) => (
        <span key={w.label} className="win">
          <span className="meter-l" aria-hidden="true"><span style={{ width: `${Math.min(100, w.used)}%` }} /></span>
          {w.label} {Math.round(w.used)}%{w.resets ? ` · resets ${hhmm(w.resets)}` : ''}
        </span>
      ))}
      {u.windows.length === 0 && <span className="win">no limit reading yet</span>}
      {(u.spent_today > 0 || u.budget) && <span className="win">${u.spent_today.toFixed(2)} today{u.budget ? ` of $${u.budget.toFixed(2)}` : ''}</span>}
      {held > 0 && <span className="win">{held} wake{held === 1 ? '' : 's'} held</span>}
    </span>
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
