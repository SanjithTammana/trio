import { useCallback, useEffect, useRef, useState } from 'react';
import {
  agentNames,
  fetchConfig,
  fetchExtensions,
  fetchGroups,
  fetchToolchains,
  fetchVersion,
  importThemeAsset,
  removeGroup,
  saveConfig,
  saveGroup,
  type DetectedToolchain,
  type GroupCfg,
  type ImportedTheme,
  type OrchestrationCfg,
  type SafeConfig,
  type SafeConfigPatch,
  type ToolchainCfg,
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
  const [detectedTc, setDetectedTc] = useState<DetectedToolchain[]>([]);
  const [themes, setThemes] = useState<ImportedTheme[]>([]);
  const [keymapPreset, setKeymapPreset] = useState(() =>
    typeof localStorage !== 'undefined' ? (localStorage.getItem('trio_keymap') ?? 'vscode') : 'vscode',
  );
  const [themeKind, setThemeKind] = useState<'vscode-theme' | 'jetbrains-icls'>('vscode-theme');
  const [themeName, setThemeName] = useState('');
  const [themeContent, setThemeContent] = useState('');
  const [themeMsg, setThemeMsg] = useState<string | null>(null);
  const [meDraft, setMeDraft] = useState('');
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
      fetchToolchains(ac.signal).then((r) => setDetectedTc(r.detected)).catch(() => {}),
      fetchExtensions(ac.signal).then((r) => setThemes(r.themes)).catch(() => {}),
    ]);
  }, []);

  useEffect(() => {
    if (config.data?.me !== undefined) setMeDraft(config.data.me);
  }, [config.data?.me]);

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
                <span>Your handle (<code>me</code>)</span>
                <span style={{ display: 'inline-flex', gap: 6 }}>
                  <input
                    type="text"
                    value={meDraft}
                    onChange={(e) => setMeDraft(e.target.value)}
                    placeholder="e.g. sanjith"
                    aria-label="Your handle"
                    style={{ width: 120, padding: '3px 7px', borderRadius: 6, border: '1px solid var(--line-2)', background: 'var(--bg)', color: 'var(--ink)', font: 'inherit', fontSize: 12.5 }}
                  />
                  <button
                    type="button"
                    className="harness-badge harness-toggle is-on"
                    disabled={saving || !meDraft.trim()}
                    onClick={() => void applyPatch({ me: meDraft.trim() })}
                  >
                    Save
                  </button>
                </span>
              </label>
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
                <span>Eco Mode (route routine tasks)</span>
                <button
                  type="button"
                  className="harness-btn"
                  disabled={saving}
                  onClick={() => void applyPatch({ eco_mode: !config.data?.eco_mode })}
                >
                  {config.data.eco_mode ? 'Enabled' : 'Disabled'}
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

        <article className="harness-card">
          <h3>Toolchains &amp; Interpreters</h3>
          <p className="harness-muted" style={{ marginTop: 0 }}>
            Propagated automatically to the embedded terminal and LSP servers.
          </p>
          <div className="harness-settings">
            {(['python', 'rust', 'node', 'go', 'java', 'cc'] as const).map((kind) => {
              const opts = detectedTc.filter((t) => t.kind === kind);
              const cur = config.data?.toolchains?.[kind] ?? '';
              return (
                <label key={kind} className="harness-setting-row">
                  <span>{kind === 'cc' ? 'C / C++' : kind.charAt(0).toUpperCase() + kind.slice(1)}</span>
                  <select
                    value={cur}
                    disabled={saving || !config.data}
                    aria-label={`${kind} toolchain`}
                    onChange={(e) => {
                      const nextTc: ToolchainCfg = { ...(config.data?.toolchains ?? {}), [kind]: e.target.value || null };
                      void applyPatch({ toolchains: nextTc });
                    }}
                  >
                    <option value="">System default</option>
                    {cur && !opts.some((o) => o.path === cur) && (
                      <option value={cur}>{cur}</option>
                    )}
                    {opts.map((o) => (
                      <option key={`${o.kind}:${o.path}`} value={o.path}>
                        {o.label}{o.version ? ` (${o.version})` : ''}
                      </option>
                    ))}
                  </select>
                </label>
              );
            })}
          </div>
        </article>

        <article className="harness-card">
          <h3>IDE Keymap &amp; Extension Import</h3>
          <div className="harness-settings">
            <label className="harness-setting-row">
              <span>Keymap preset</span>
              <select
                value={keymapPreset}
                aria-label="Keymap preset"
                onChange={(e) => {
                  const v = e.target.value;
                  setKeymapPreset(v);
                  localStorage.setItem('trio_keymap', v);
                }}
              >
                <option value="vscode">VS Code (F12 def, Ctrl+P)</option>
                <option value="jetbrains">JetBrains (Ctrl+B def, Shift+Shift)</option>
              </select>
            </label>
            <form
              className="harness-form"
              style={{ flexDirection: 'column', alignItems: 'stretch' }}
              onSubmit={(e) => {
                e.preventDefault();
                if (!themeName.trim() || !themeContent.trim()) return;
                setThemeMsg(null);
                void importThemeAsset(token, themeKind, themeName.trim(), themeContent)
                  .then((res) => {
                    setThemes((prev) => [...prev.filter((t) => t.id !== res.theme.id), res.theme]);
                    setThemeName('');
                    setThemeContent('');
                    setThemeMsg(`Imported ${res.theme.name} (${res.theme.source}).`);
                  })
                  .catch((err) => setThemeMsg(err instanceof Error ? err.message : String(err)));
              }}
            >
              <div style={{ display: 'flex', gap: 6 }}>
                <select value={themeKind} onChange={(e) => setThemeKind(e.target.value as 'vscode-theme' | 'jetbrains-icls')} aria-label="Theme format">
                  <option value="vscode-theme">VS Code theme (.json)</option>
                  <option value="jetbrains-icls">JetBrains scheme (.icls)</option>
                </select>
                <input type="text" value={themeName} onChange={(e) => setThemeName(e.target.value)} placeholder="Theme name" aria-label="Theme name" />
              </div>
              <textarea
                rows={3}
                value={themeContent}
                onChange={(e) => setThemeContent(e.target.value)}
                placeholder="Paste VS Code .json theme or JetBrains .icls XML…"
                aria-label="Theme content"
                style={{ fontFamily: 'var(--mono)', fontSize: 11.5, padding: 6, borderRadius: 6, border: '1px solid var(--line-2)', background: 'var(--bg)', color: 'var(--ink)' }}
              />
              <button type="submit" className="harness-btn">Import theme</button>
            </form>
            {themeMsg && <p className="harness-muted" role="status">{themeMsg}</p>}
            {themes.length > 0 && (
              <p className="harness-muted" style={{ margin: 0 }}>
                Imported: {themes.map((t) => `${t.name} (${t.source})`).join(', ')}
              </p>
            )}
          </div>
        </article>

        <article className="harness-card harness-wide">
          <h3>Model Orchestration &amp; Subagent Limits</h3>
          <p className="harness-muted" style={{ marginTop: 0 }}>
            Control how agents delegate to each other, cap concurrency/subagents, and keep human-initiated wakes from burning the hop budget.
          </p>
          {(() => {
            const orch: OrchestrationCfg = config.data?.orchestration ?? {
              recipe: 'free',
              max_concurrent_agents: 2,
              max_subagents: 4,
              count_human_wake: false,
              allow_orchestrate: {},
            };
            const updateOrch = (patch: Partial<OrchestrationCfg>) =>
              void applyPatch({ orchestration: { ...orch, ...patch } });
            const agents = agentNames();
            return (
              <div className="harness-settings">
                <div className="harness-grid">
                  <label className="harness-setting-row">
                    <span>Orchestration recipe</span>
                    <select value={orch.recipe} disabled={saving} aria-label="Orchestration recipe" onChange={(e) => updateOrch({ recipe: e.target.value })}>
                      <option value="free">Free chat (any mention)</option>
                      <option value="plan-review">Plan → Review</option>
                      <option value="proposer-critic">Proposer → Critic</option>
                      <option value="parallel-worktrees">Parallel Worktrees</option>
                      <option value="security-gate">Security Gate</option>
                    </select>
                  </label>
                  <label className="harness-setting-row">
                    <span>Max concurrent agents</span>
                    <select value={orch.max_concurrent_agents} disabled={saving} aria-label="Max concurrent agents" onChange={(e) => updateOrch({ max_concurrent_agents: Number(e.target.value) })}>
                      {[1, 2, 3, 4, 6, 8].map((n) => <option key={n} value={n}>{n} concurrent</option>)}
                    </select>
                  </label>
                  <label className="harness-setting-row">
                    <span>Max subagents per task</span>
                    <select value={orch.max_subagents} disabled={saving} aria-label="Max subagents per task" onChange={(e) => updateOrch({ max_subagents: Number(e.target.value) })}>
                      {[0, 1, 2, 4, 8, 16].map((n) => <option key={n} value={n}>{n} subagents</option>)}
                    </select>
                  </label>
                  <label className="harness-setting-row">
                    <span>Count human wake in hop budget</span>
                    <button type="button" className="harness-btn" disabled={saving} onClick={() => updateOrch({ count_human_wake: !orch.count_human_wake })}>
                      {orch.count_human_wake ? 'Yes (counts)' : 'No (agent hops only)'}
                    </button>
                  </label>
                </div>
                {agents.length > 1 && (
                  <div style={{ marginTop: 8 }}>
                    <div className="harness-muted" style={{ fontSize: 12, marginBottom: 6 }}>
                      Who can orchestrate whom (toggle allowed delegations):
                    </div>
                    <div style={{ display: 'grid', gap: 6 }}>
                      {agents.map((src) => {
                        const allowedList = orch.allow_orchestrate[src] ?? [];
                        return (
                          <div key={src} className="harness-row" style={{ gap: 8, flexWrap: 'wrap' }}>
                            <span><strong>@{src}</strong> can wake →</span>
                            <span style={{ display: 'inline-flex', gap: 6, flexWrap: 'wrap' }}>
                              {agents.filter((t) => t !== src).map((target) => {
                                const on = allowedList.includes(target);
                                return (
                                  <button
                                    key={target}
                                    type="button"
                                    disabled={saving}
                                    className={`harness-badge harness-toggle ${on ? 'is-on' : ''}`}
                                    onClick={() => {
                                      const nextList = on
                                        ? allowedList.filter((x) => x !== target)
                                        : [...allowedList, target];
                                      updateOrch({
                                        allow_orchestrate: { ...orch.allow_orchestrate, [src]: nextList },
                                      });
                                    }}
                                  >
                                    @{target} {on ? '✓' : '+'}
                                  </button>
                                );
                              })}
                            </span>
                          </div>
                        );
                      })}
                    </div>
                  </div>
                )}
              </div>
            );
          })()}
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
