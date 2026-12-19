import { useCallback, useEffect, useRef, useState } from 'react';
import {
  fetchConfig,
  fetchGroups,
  fetchVersion,
  removeGroup,
  saveConfig,
  saveGroup,
  type GroupCfg,
  type SafeConfig,
  type SafeConfigPatch,
  type VersionInfo,
} from '../api';
import { initCard, runCard, type CardState } from './shared';

export function SettingsPage({ room, token }: { room: string; token: string }) {
  const [config, setConfig] = useState<CardState<SafeConfig>>(initCard);
  const [groups, setGroups] = useState<CardState<Record<string, GroupCfg>>>(initCard);
  const [version, setVersion] = useState<CardState<VersionInfo>>(initCard);
  const [grpName, setGrpName] = useState('');
  const [grpFolders, setGrpFolders] = useState('');
  const [grpCtx, setGrpCtx] = useState('');
  const [grpMsg, setGrpMsg] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveMsg, setSaveMsg] = useState<string | null>(null);
  const loadAcRef = useRef<AbortController | null>(null);

  const load = useCallback(async () => {
    loadAcRef.current?.abort();
    const ac = new AbortController();
    loadAcRef.current = ac;
    setConfig((p) => ({ ...p, loading: true, error: null }));
    setGroups((p) => ({ ...p, loading: true, error: null }));
    setVersion((p) => ({ ...p, loading: true, error: null }));
    await Promise.all([
      runCard(fetchConfig, setConfig, ac.signal),
      runCard((sig) => fetchGroups(sig).then((r) => r.groups), setGroups, ac.signal),
      runCard(fetchVersion, setVersion, ac.signal),
    ]);
  }, []);

  useEffect(() => {
    void load();
    return () => { loadAcRef.current?.abort(); };
  }, [load, room]);

  const applyPatch = async (patch: SafeConfigPatch) => {
    setSaving(true);
    setSaveMsg(null);
    try {
      const res = await saveConfig(token, patch);
      setConfig({ data: res.config, error: null, loading: false });
      setSaveMsg(res.restart_required ? 'Saved (restart room server to apply shared_cache).' : 'Saved.');
    } catch (err) {
      setSaveMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const onSaveGroup = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = grpName.trim();
    if (!name) {
      setGrpMsg('Enter a group name.');
      return;
    }
    const folders = grpFolders.split(',').map((s) => s.trim()).filter(Boolean);
    setGrpMsg(null);
    try {
      const res = await saveGroup(token, name, folders, grpCtx.trim());
      setGroups({ data: res.groups, error: null, loading: false });
      setGrpName('');
      setGrpFolders('');
      setGrpCtx('');
      setGrpMsg('Saved group.');
    } catch (err) {
      setGrpMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const onRemoveGroup = async (name: string) => {
    setGrpMsg(null);
    try {
      const res = await removeGroup(token, name);
      setGroups({ data: res.groups, error: null, loading: false });
    } catch (err) {
      setGrpMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const loading = config.loading || groups.loading || version.loading;

  return (
    <section className="view-pane" aria-label="Settings and Workspace Groups">
      <div className="harness-head">
        <div>
          <h2>Settings</h2>
          <p className="harness-sub">Room configuration, updates, and subproject workspace groups for <code>{room}</code>.</p>
        </div>
        <button type="button" className="harness-btn" disabled={loading} onClick={() => void load()}>
          {loading ? 'Refreshing…' : 'Refresh'}
        </button>
      </div>

      <div className="harness-grid">
        <article className="harness-card">
          <h3>Room Settings</h3>
          {config.error && <p className="harness-err" role="alert">{config.error}</p>}
          {config.data ? (
            <div className="harness-settings">
              <label className="harness-setting-row">
                <span>Shared worktree cache</span>
                <button
                  type="button"
                  className="harness-btn"
                  disabled={saving}
                  onClick={() => void applyPatch({ shared_cache: !config.data?.shared_cache })}
                >
                  {config.data.shared_cache ? 'Enabled' : 'Disabled'}
                </button>
              </label>
              <label className="harness-setting-row">
                <span>Hop budget</span>
                <select
                  value={config.data.hop_budget}
                  disabled={saving}
                  aria-label="Hop budget"
                  onChange={(e) => void applyPatch({ hop_budget: Number(e.target.value) })}
                >
                  {Array.from(new Set([config.data.hop_budget, 2, 3, 5, 8, 12, 20, 30, 50].filter((n) => n >= 1 && n <= 50)))
                    .sort((a, b) => a - b)
                    .map((n) => (
                      <option key={n} value={n}>{n} hops</option>
                    ))}
                </select>
              </label>
              <label className="harness-setting-row">
                <span>Claude prompt cache TTL</span>
                <select
                  value={config.data.cache_ttl}
                  disabled={saving}
                  aria-label="Cache TTL"
                  onChange={(e) => void applyPatch({ cache_ttl: e.target.value })}
                >
                  <option value="1h">1h (default)</option>
                  <option value="5m">5m</option>
                  <option value="off">off</option>
                </select>
              </label>
              {saveMsg && <p className="harness-muted" role="status">{saveMsg}</p>}
            </div>
          ) : (
            !config.error && <p className="harness-muted">Loading settings…</p>
          )}
        </article>

        <article className="harness-card">
          <h3>Trio Environment &amp; Updates</h3>
          <div className="harness-settings">
            <div className="harness-setting-row">
              <span>Current room</span>
              <code>{room}</code>
            </div>
            <div className="harness-setting-row">
              <span>Version</span>
              <code>{version.data ? `v${version.data.version}` : '…'}</code>
            </div>
            <div className="harness-setting-row">
              <span>Update check</span>
              <code>trio update --check</code>
            </div>
            <p className="harness-muted" style={{ margin: 0 }}>
              Uses GitHub CLI (<code>gh</code>) to check releases and update Trio in place without reinstalling manually.
            </p>
          </div>
        </article>

        <article className="harness-card harness-wide">
          <h3>Workspace Groups</h3>
          <form className="harness-form" onSubmit={(e) => void onSaveGroup(e)}>
            <input type="text" value={grpName} onChange={(e) => setGrpName(e.target.value)} placeholder="Group name (e.g. backend)" aria-label="Group name" />
            <input type="text" value={grpFolders} onChange={(e) => setGrpFolders(e.target.value)} placeholder="Folders comma-separated (e.g. src, tests)" aria-label="Group folders" />
            <input type="text" value={grpCtx} onChange={(e) => setGrpCtx(e.target.value)} placeholder="Optional context note" aria-label="Group context" />
            <button type="submit" className="harness-btn" disabled={loading}>Save group</button>
          </form>
          {grpMsg && <p className="harness-muted" role="status">{grpMsg}</p>}
          {groups.error && <p className="harness-err" role="alert">{groups.error}</p>}
          {groups.data && Object.keys(groups.data).length > 0 ? (
            <ul className="harness-list">
              {Object.entries(groups.data).map(([name, g]) => (
                <li key={name}>
                  <div className="harness-row">
                    <span><strong>{name}</strong> <code>{g.folders.join(', ') || '(no folders)'}</code></span>
                    <button type="button" className="harness-badge harness-toggle" onClick={() => void onRemoveGroup(name)}>Remove</button>
                  </div>
                  {g.context && <p className="harness-muted">{g.context}</p>}
                </li>
              ))}
            </ul>
          ) : (
            !groups.error && <p className="harness-muted">No subproject groups configured yet.</p>
          )}
        </article>
      </div>
    </section>
  );
}
