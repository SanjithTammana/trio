import { useEffect, useState } from 'react';
import {
  fetchModels,
  fetchRooms,
  nameOf,
  openRoom,
  setAgentModel,
  setPaused,
  timeLabel,
  type Catalogs,
  type RoomSummary,
  type Snapshot,
} from '../api';
import { isNative, nativeBridge } from '../native-bridge';

export type NavView = 'chat' | 'map' | 'files' | 'tools' | 'metrics' | 'hygiene' | 'settings';

const NAV_ITEMS: { id: NavView; label: string; key: string }[] = [
  { id: 'chat', label: 'Chat', key: 'c' },
  { id: 'map', label: 'Map', key: 'g' },
  { id: 'files', label: 'Files & Diff', key: 'f' },
  { id: 'tools', label: 'Tools & MCP', key: 't' },
  { id: 'metrics', label: 'Metrics & OTLP', key: 'm' },
  { id: 'hygiene', label: 'Hygiene & Map', key: 'h' },
  { id: 'settings', label: 'Settings', key: 's' },
];

export function Sidebar({
  snap,
  view,
  onSelect,
  collapsed,
  onCloseMobile,
}: {
  snap: Snapshot;
  view: NavView;
  onSelect: (v: NavView) => void;
  collapsed: boolean;
  onCloseMobile: () => void;
}) {
  const [roomsOpen, setRoomsOpen] = useState(false);
  const [rooms, setRooms] = useState<RoomSummary[] | null>(null);
  const [openAgent, setOpenAgent] = useState<string | null>(null);
  const [cats, setCats] = useState<Catalogs | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    if (!roomsOpen || rooms) return;
    let alive = true;
    fetchRooms().then(
      (r) => alive && setRooms(r),
      () => alive && setRooms([]),
    );
    return () => { alive = false; };
  }, [roomsOpen, rooms]);

  useEffect(() => {
    if (!openAgent || cats) return;
    let alive = true;
    fetchModels().then(
      (c) => alive && setCats(c),
      () => alive && setCats({}),
    );
    return () => { alive = false; };
  }, [openAgent, cats]);

  if (collapsed) return null;

  const agentKeys = Object.keys(snap.agents).sort((a, b) => {
    const oa = snap.agents[a]?.order ?? 1000;
    const ob = snap.agents[b]?.order ?? 1000;
    return oa - ob || a.localeCompare(b);
  });

  const pickRoom = async (r: RoomSummary) => {
    if (r.current) {
      setRoomsOpen(false);
      return;
    }
    try {
      window.location.href = await openRoom(snap.token, r.path);
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    }
  };

  const changeModel = async (agent: string, model: string) => {
    setBusy(agent);
    setErr(null);
    try {
      const msg = await setAgentModel(snap.token, agent, model);
      if (msg) setErr(msg);
    } finally {
      setBusy(null);
    }
  };

  const togglePause = async () => {
    setBusy('__pause__');
    try {
      await setPaused(snap.token, !snap.paused);
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <div className="sb-backdrop" aria-hidden onClick={onCloseMobile} />
      <aside className="sidebar" aria-label="Workspace sidebar">
        <div className="sb-section">
          <span className="sb-label">Room</span>
          <button
            type="button"
            className="sb-room-btn"
            aria-expanded={roomsOpen}
            onClick={() => setRoomsOpen((v) => !v)}
          >
            <span>{snap.room}</span>
            <small aria-hidden>{roomsOpen ? '▴' : '▾'}</small>
          </button>
          {roomsOpen && (
            <div className="sb-room-list" role="menu">
              {rooms === null && <small style={{ padding: '4px 6px' }}>Loading rooms…</small>}
              {rooms?.map((r) => (
                <button
                  key={r.path}
                  type="button"
                  role="menuitem"
                  className={r.current ? 'on' : ''}
                  onClick={() => void pickRoom(r)}
                >
                  <b>{r.name}</b>
                  <small>
                    {r.in_flight > 0 ? `${r.in_flight} in flight` : r.running ? 'open' : 'idle'}
                    {r.last ? ` · ${timeLabel(r.last)}` : ''}
                  </small>
                </button>
              ))}
              {isNative() && (
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    nativeBridge.openHome().then((r) => { window.location.href = r.url; }).catch(() => {});
                  }}
                >
                  <b>Rooms &amp; Setup…</b>
                </button>
              )}
            </div>
          )}
        </div>

        <nav className="sb-section sb-nav" aria-label="Views">
          <span className="sb-label">Views</span>
          {NAV_ITEMS.map((item) => (
            <button
              key={item.id}
              id={`tab-${item.id}`}
              type="button"
              aria-current={view === item.id ? 'page' : undefined}
              className={view === item.id ? 'on' : ''}
              onClick={() => {
                onSelect(item.id);
                onCloseMobile();
              }}
            >
              <span>{item.label}</span>
              <kbd>{item.key}</kbd>
            </button>
          ))}
        </nav>

        <div className="sb-section">
          <span className="sb-label">Agents &amp; Models ({agentKeys.length})</span>
          <div className="sb-agents">
            {agentKeys.map((key) => {
              const a = snap.agents[key];
              const live = Boolean(a?.running || snap.graph.now[key]?.running);
              const modelName = a?.model || a?.attached || (a?.enabled ? 'default' : 'off');
              const isOpen = openAgent === key;
              const catalogKey = a?.harness || key;
              const list = cats?.[catalogKey]?.models ?? [];
              return (
                <div key={key} className="sb-agent">
                  <button
                    type="button"
                    className="sb-agent-head"
                    aria-expanded={isOpen}
                    onClick={() => setOpenAgent(isOpen ? null : key)}
                  >
                    <span className="sb-agent-name">
                      <i className={`sb-dot ${live ? 'live' : a?.enabled ? 'on' : ''}`} aria-hidden />
                      <span>{nameOf(key, snap.me)}</span>
                    </span>
                    <span className="sb-badge" title={modelName}>{modelName}</span>
                  </button>
                  {isOpen && (
                    list.length > 0 ? (
                      <select
                        aria-label={`Model for ${key}`}
                        value={a?.model ?? ''}
                        disabled={busy === key}
                        onChange={(e) => void changeModel(key, e.target.value)}
                      >
                        <option value="">default</option>
                        {list.map((m) => (
                          <option key={m.id} value={m.id}>{m.label || m.id}</option>
                        ))}
                      </select>
                    ) : (
                      <small className="muted" style={{ fontSize: 11 }}>
                        {live ? 'running…' : a?.enabled ? 'ready' : 'disabled'}
                      </small>
                    )
                  )}
                </div>
              );
            })}
          </div>
        </div>

        {err && <p className="harness-err" style={{ margin: 0 }} role="alert">{err}</p>}

        <div className="sb-foot">
          <div className="sb-budget">
            <span>{snap.paused ? 'Paused' : 'Wake budget'}</span>
            <strong>{snap.hop}/{snap.budget}</strong>
          </div>
          <button
            type="button"
            className="harness-btn"
            disabled={busy === '__pause__'}
            onClick={() => void togglePause()}
          >
            {snap.paused ? 'Resume agents' : 'Pause agents'}
          </button>
        </div>
      </aside>
    </>
  );
}
