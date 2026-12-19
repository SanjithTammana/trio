import { useCallback, useEffect, useRef, useState } from 'react';
import {
  fetchAutomate,
  fetchCache,
  fetchCodeMap,
  fetchConfig,
  fetchContext,
  fetchGitDiff,
  fetchGroups,
  fetchHandoff,
  fetchHygiene,
  fetchMarkdownFile,
  fetchMarkdownList,
  fetchOtel,
  fetchPrStatus,
  fetchSpend,
  fetchStorage,
  fetchTools,
  fetchVersion,
  removeGroup,
  saveConfig,
  saveGroup,
  type AutomateReport,
  type CacheReport,
  type CodeMapOverview,
  type ContextSlice,
  type DiffView,
  type FileView,
  type GroupCfg,
  type HygieneReport,
  type OtelReport,
  type PrStatus,
  type SafeConfig,
  type SafeConfigPatch,
  type SpendReport,
  type StorageReport,
  type ToolInventory,
  type VersionInfo,
} from './api';
import { Markdown } from './Detail';

type CardState<T> = { data: T | null; error: string | null; loading: boolean };
const initCard = <T,>(): CardState<T> => ({ data: null, error: null, loading: true });

export function Harness({ room, token }: { room: string; token: string }) {
  const [spend, setSpend] = useState<CardState<SpendReport>>(initCard);
  const [cache, setCache] = useState<CardState<CacheReport>>(initCard);
  const [tools, setTools] = useState<CardState<ToolInventory>>(initCard);
  const [automate, setAutomate] = useState<CardState<AutomateReport>>(initCard);
  const [config, setConfig] = useState<CardState<SafeConfig>>(initCard);
  const [groups, setGroups] = useState<CardState<Record<string, GroupCfg>>>(initCard);
  const [grpName, setGrpName] = useState('');
  const [grpFolders, setGrpFolders] = useState('');
  const [grpCtx, setGrpCtx] = useState('');
  const [grpMsg, setGrpMsg] = useState<string | null>(null);
  const [files, setFiles] = useState<CardState<string[]>>(initCard);
  const [pr, setPr] = useState<CardState<PrStatus>>(initCard);
  const [otel, setOtel] = useState<CardState<OtelReport>>(initCard);
  const [version, setVersion] = useState<CardState<VersionInfo>>(initCard);
  const [storage, setStorage] = useState<CardState<StorageReport>>(initCard);
  const [hygiene, setHygiene] = useState<CardState<HygieneReport>>(initCard);
  const [codemap, setCodemap] = useState<CardState<CodeMapOverview>>(initCard);
  const [selectedFile, setSelectedFile] = useState<string>('');
  const [fileView, setFileView] = useState<FileView | null>(null);
  const [diffView, setDiffView] = useState<DiffView | null>(null);
  const [inspectorErr, setInspectorErr] = useState<string | null>(null);
  const [inspectorBusy, setInspectorBusy] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveMsg, setSaveMsg] = useState<string | null>(null);
  const [handoffMsg, setHandoffMsg] = useState<string | null>(null);

  const [query, setQuery] = useState('');
  const [budget, setBudget] = useState(4000);
  const [ctx, setCtx] = useState<ContextSlice | null>(null);
  const [ctxError, setCtxError] = useState<string | null>(null);
  const [ctxBusy, setCtxBusy] = useState(false);

  const loadAcRef = useRef<AbortController | null>(null);
  const ctxAcRef = useRef<AbortController | null>(null);
  const docAcRef = useRef<AbortController | null>(null);

  const runCard = async <T,>(
    fetcher: (signal: AbortSignal) => Promise<T>,
    setState: React.Dispatch<React.SetStateAction<CardState<T>>>,
    signal: AbortSignal,
  ) => {
    try {
      const data = await fetcher(signal);
      if (!signal.aborted) setState({ data, error: null, loading: false });
    } catch (err) {
      if (!signal.aborted) {
        setState((prev) => ({
          data: prev.data,
          error: err instanceof Error ? err.message : String(err),
          loading: false,
        }));
      }
    }
  };

  const loadAll = useCallback(async () => {
    loadAcRef.current?.abort();
    const ac = new AbortController();
    loadAcRef.current = ac;
    const { signal } = ac;

    setSpend((p) => ({ ...p, loading: true, error: null }));
    setCache((p) => ({ ...p, loading: true, error: null }));
    setTools((p) => ({ ...p, loading: true, error: null }));
    setAutomate((p) => ({ ...p, loading: true, error: null }));
    setConfig((p) => ({ ...p, loading: true, error: null }));
    setGroups((p) => ({ ...p, loading: true, error: null }));
    setFiles((p) => ({ ...p, loading: true, error: null }));
    setPr((p) => ({ ...p, loading: true, error: null }));
    setOtel((p) => ({ ...p, loading: true, error: null }));
    setVersion((p) => ({ ...p, loading: true, error: null }));
    setStorage((p) => ({ ...p, loading: true, error: null }));
    setHygiene((p) => ({ ...p, loading: true, error: null }));
    setCodemap((p) => ({ ...p, loading: true, error: null }));

    // Lightweight endpoints that do not acquire REPORT_SEM run immediately alongside wave 1.
    const fast = Promise.all([
      runCard(fetchOtel, setOtel, signal),
      runCard(fetchVersion, setVersion, signal),
    ]);

    // Server REPORT_SEM allows 2 concurrent report jobs; stagger into pairs so we never 503 ourselves.
    await Promise.all([
      runCard(fetchSpend, setSpend, signal),
      runCard(fetchCache, setCache, signal),
    ]);
    if (signal.aborted) return;
    await Promise.all([
      runCard(fetchTools, setTools, signal),
      runCard(fetchAutomate, setAutomate, signal),
    ]);
    if (signal.aborted) return;
    await Promise.all([
      runCard(fetchConfig, setConfig, signal),
      runCard((sig) => fetchMarkdownList(sig).then((r) => r.files), setFiles, signal),
    ]);
    if (signal.aborted) return;
    await Promise.all([
      runCard((sig) => fetchGroups(sig).then((r) => r.groups), setGroups, signal),
      runCard(fetchPrStatus, setPr, signal),
    ]);
    if (signal.aborted) return;
    await Promise.all([
      runCard(fetchStorage, setStorage, signal),
      fast,
    ]);
    if (signal.aborted) return;
    await Promise.all([
      runCard(fetchHygiene, setHygiene, signal),
      runCard(fetchCodeMap, setCodemap, signal),
    ]);
  }, []);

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

  const applyPatch = async (patch: SafeConfigPatch) => {
    setSaving(true);
    setSaveMsg(null);
    try {
      const res = await saveConfig(token, patch);
      setConfig({ data: res.config, error: null, loading: false });
      setSaveMsg(res.restart_required ? 'Saved (restart room server to apply shared_cache).' : 'Saved.');
      void loadAll();
    } catch (err) {
      setSaveMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  useEffect(() => {
    void loadAll();
    return () => {
      loadAcRef.current?.abort();
      ctxAcRef.current?.abort();
      docAcRef.current?.abort();
    };
  }, [loadAll, room]);

  const openMarkdown = (relPath: string) => {
    setSelectedFile(relPath);
    if (!relPath) {
      setFileView(null);
      return;
    }
    docAcRef.current?.abort();
    const ac = new AbortController();
    docAcRef.current = ac;
    setInspectorBusy(true);
    setInspectorErr(null);
    setDiffView(null);
    fetchMarkdownFile(relPath, ac.signal)
      .then((fv) => {
        if (!ac.signal.aborted) setFileView(fv);
      })
      .catch((err) => {
        if (!ac.signal.aborted) {
          setFileView(null);
          setSelectedFile('');
          setInspectorErr(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => {
        if (!ac.signal.aborted) setInspectorBusy(false);
      });
  };

  const loadDiff = () => {
    docAcRef.current?.abort();
    const ac = new AbortController();
    docAcRef.current = ac;
    setInspectorBusy(true);
    setInspectorErr(null);
    setFileView(null);
    setSelectedFile('');
    fetchGitDiff(ac.signal)
      .then((dv) => {
        if (!ac.signal.aborted) setDiffView(dv);
      })
      .catch((err) => {
        if (!ac.signal.aborted) {
          setDiffView(null);
          setInspectorErr(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => {
        if (!ac.signal.aborted) setInspectorBusy(false);
      });
  };

  const onResolve = (e: React.FormEvent) => {
    e.preventDefault();
    const q = query.trim();
    if (!q) {
      setCtxError('Enter a query to preview trait context routing.');
      return;
    }
    ctxAcRef.current?.abort();
    const ac = new AbortController();
    ctxAcRef.current = ac;
    setCtxBusy(true);
    setCtxError(null);
    fetchContext(q, budget, ac.signal)
      .then((res) => {
        if (!ac.signal.aborted) setCtx(res);
      })
      .catch((err) => {
        if (!ac.signal.aborted) {
          setCtx(null);
          setCtxError(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => {
        if (!ac.signal.aborted) setCtxBusy(false);
      });
  };

  const pct = (v: number) => `${(v * 100).toFixed(1)}%`;
  const copyHandoff = async () => {
    setHandoffMsg(null);
    try {
      const res = await fetchHandoff();
      await navigator.clipboard.writeText(res.markdown);
      setHandoffMsg('Handoff copied.');
    } catch (err) {
      setHandoffMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const anyLoading = spend.loading || cache.loading || tools.loading || automate.loading || config.loading || groups.loading || files.loading || pr.loading || otel.loading || version.loading || storage.loading || hygiene.loading || codemap.loading;
  const fmtBytes = (b: number) => b >= 1024 ** 3 ? `${(b / 1024 ** 3).toFixed(2)} GiB` : `${(b / 1024 ** 2).toFixed(1)} MiB`;

  return (
    <section className="harness" aria-label="Harness analytics and configuration">
      <div className="harness-head">
        <div>
          <h2>Harness</h2>
          <p className="harness-sub">
            Spend, shared cache, composable tools, automation candidates, and trait context routing for <code>{room}</code>
            {version.data ? <> · Trio <code>v{version.data.version}</code> (check updates: <code>trio update --check</code>, requires <code>gh</code>)</> : null}
            {storage.data ? <> · Storage <strong>{fmtBytes(storage.data.total_bytes)}</strong></> : null}.
            {handoffMsg ? <> · <span role="status">{handoffMsg}</span></> : null}
          </p>
        </div>
        <div className="harness-form">
          <button type="button" className="harness-btn" onClick={() => void copyHandoff()}>
            Copy handoff
          </button>
          <button type="button" className="harness-btn" onClick={() => void loadAll()} disabled={anyLoading}>
            {anyLoading ? 'Refreshing…' : 'Refresh'}
          </button>
        </div>
      </div>

      <div className="harness-grid">
        <article className="harness-card">
          <h3>GitHub PR &amp; CI</h3>
          {pr.error && <p className="harness-err" role="alert">{pr.error}</p>}
          {pr.data ? (
            pr.data.open ? (
              <>
                <div className="harness-row">
                  <span><strong>#{pr.data.number}</strong> {pr.data.title}</span>
                  <span className="harness-badge">{pr.data.state}</span>
                </div>
                <div className="harness-stats" style={{ marginTop: 8 }}>
                  <div><span>CI Pass</span><strong>{pr.data.ci.passed}</strong></div>
                  <div><span>CI Fail</span><strong>{pr.data.ci.failed}</strong></div>
                  <div><span>Pending</span><strong>{pr.data.ci.pending}</strong></div>
                  <div><span>Reviews</span><strong>{pr.data.reviews.length}</strong></div>
                </div>
                {pr.data.review_decision && (
                  <p className="harness-muted">Decision: <strong>{pr.data.review_decision}</strong></p>
                )}
              </>
            ) : (
              <p className="harness-muted">No open PR for branch <code>{pr.data.branch}</code>.</p>
            )
          ) : (
            !pr.error && <p className="harness-muted">Checking GitHub PR status…</p>
          )}
        </article>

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
          <h3>Spend &amp; Cache Efficiency</h3>
          {spend.error && <p className="harness-err" role="alert">{spend.error}</p>}
          {spend.data ? (
            <>
              <div className="harness-stats">
                <div><span>Cost</span><strong>${spend.data.total_cost_usd.toFixed(4)}</strong></div>
                <div><span>Runs</span><strong>{spend.data.total_runs} ({spend.data.total_failed_runs} failed)</strong></div>
                <div><span>Cache Hit</span><strong>{pct(spend.data.cache_hit_ratio)}</strong></div>
                <div><span>Tokens</span><strong>{(spend.data.total_input_tokens + spend.data.total_output_tokens).toLocaleString()}</strong></div>
              </div>
              {Object.keys(spend.data.agents).length > 0 && (
                <table className="harness-table">
                  <thead>
                    <tr><th>Agent</th><th>Runs</th><th>Cost</th><th>Hit %</th></tr>
                  </thead>
                  <tbody>
                    {Object.entries(spend.data.agents).map(([name, a]) => (
                      <tr key={name}>
                        <td>{name}</td>
                        <td>{a.runs}{a.failed_runs > 0 ? ` (${a.failed_runs}f)` : ''}</td>
                        <td>${a.cost_usd.toFixed(4)}</td>
                        <td>{pct(a.cache_hit_ratio)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
              {spend.data.hints.length > 0 && (
                <ul className="harness-list">
                  {spend.data.hints.map((h, i) => <li key={i}>{h}</li>)}
                </ul>
              )}
            </>
          ) : (
            !spend.error && <p className="harness-muted">Loading spend summary…</p>
          )}
        </article>

        <article className="harness-card">
          <h3>Automation Opportunities</h3>
          {automate.error && <p className="harness-err" role="alert">{automate.error}</p>}
          {automate.data ? (
            automate.data.suggestions.length > 0 ? (
              <ul className="harness-list">
                {automate.data.suggestions.map((s) => (
                  <li key={s.pattern}>
                    <div className="harness-row">
                      <span className="harness-badge">{s.count}x → {s.target}</span>
                      {s.est_saved_tokens > 0 && (
                        <span className="harness-muted">~{s.est_saved_tokens.toLocaleString()} tok (${s.est_saved_usd.toFixed(4)})</span>
                      )}
                    </div>
                    <code>{s.pattern}</code>
                    <p className="harness-muted">{s.recommendation}</p>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="harness-muted">No repeated workflows (&ge; {automate.data.min_count}x) across {automate.data.events_scanned} events yet.</p>
            )
          ) : (
            !automate.error && <p className="harness-muted">Scanning room ledger…</p>
          )}
        </article>

        <article className="harness-card harness-wide">
          <h3>Just-In-Time Trait Context Router</h3>
          <form className="harness-form" onSubmit={onResolve}>
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Preview routed skills & trait blocks (e.g. security audit gitleaks)"
              aria-label="Context query"
            />
            <select
              value={budget}
              onChange={(e) => setBudget(Number(e.target.value))}
              aria-label="Token budget"
            >
              <option value={1000}>1k tok</option>
              <option value={2000}>2k tok</option>
              <option value={4000}>4k tok</option>
              <option value={8000}>8k tok</option>
            </select>
            <button type="submit" className="harness-btn" disabled={ctxBusy}>
              {ctxBusy ? 'Resolving…' : 'Resolve'}
            </button>
          </form>
          {ctxError && <p className="harness-err" role="alert">{ctxError}</p>}
          {ctx && (
            <div className="harness-ctx">
              <p className="harness-muted">
                Result for <code>{ctx.query}</code> ({ctx.budget_tokens.toLocaleString()} tok budget):
              </p>
              <div className="harness-stats">
                <div><span>Loaded</span><strong>{ctx.est_tokens} / {ctx.budget_tokens} tok</strong></div>
                <div><span>Saved</span><strong>{ctx.tokens_saved} tok</strong></div>
                <div><span>Included</span><strong>{ctx.included.length}</strong></div>
                <div><span>Skipped</span><strong>{ctx.skipped.length}</strong></div>
              </div>
              {ctx.included.length > 0 && (
                <ul className="harness-list">
                  {ctx.included.map((item) => (
                    <li key={`${item.skill}:${item.block ?? 'core'}`}>
                      <code>{item.block ? `${item.skill} :: ${item.block}` : `${item.skill} (core)`}</code>
                      <span className="harness-muted"> · score {item.score} · ~{item.est_tokens} tok</span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
        </article>

        <article className="harness-card">
          <h3>Shared Worktree Cache</h3>
          {cache.error && <p className="harness-err" role="alert">{cache.error}</p>}
          {cache.data ? (
            <>
              <p className="harness-muted">
                Active: <strong>{cache.data.active_enabled ? 'enabled' : 'disabled'}</strong>
                {' · '}Saved: <strong>{cache.data.enabled ? 'enabled' : 'disabled'}</strong>
                {cache.data.restart_required && ' — Restart the room server to apply the saved change.'}
              </p>
              <ul className="harness-list">
                {cache.data.entries.map((e) => (
                  <li key={e.env}>
                    <div className="harness-row">
                      <code>{e.env}</code>
                      <span className="harness-badge">{e.exists ? 'ready' : 'on-demand'}</span>
                    </div>
                    <div className="harness-path">{e.path}</div>
                  </li>
                ))}
              </ul>
            </>
          ) : (
            !cache.error && <p className="harness-muted">Checking shared cache…</p>
          )}
        </article>

        <article className="harness-card">
          <h3>Developer Tool Registry</h3>
          {tools.error && <p className="harness-err" role="alert">{tools.error}</p>}
          {tools.data ? (
            <ul className="harness-list">
              {tools.data.tools.map((t) => (
                <li key={t.name}>
                  <div className="harness-row">
                    <span><strong>{t.name}</strong> <span className="harness-muted">({t.category})</span></span>
                    <button
                      type="button"
                      disabled={saving || !config.data}
                      className={`harness-badge harness-toggle ${!t.enabled ? 'is-off' : t.installed ? 'is-on' : ''}`}
                      onClick={() => void applyPatch({ toggle_tool: { name: t.name, enabled: !t.enabled } })}
                    >
                      {!t.enabled ? 'disabled' : t.installed ? 'ready' : 'missing'}
                    </button>
                  </div>
                  <div className="harness-muted">{t.purpose}</div>
                </li>
              ))}
            </ul>
          ) : (
            !tools.error && <p className="harness-muted">Probing tool catalog…</p>
          )}
        </article>

        <article className="harness-card harness-wide">
          <h3>Workspace Groups</h3>
          <form className="harness-form" onSubmit={(e) => void onSaveGroup(e)}>
            <input type="text" value={grpName} onChange={(e) => setGrpName(e.target.value)} placeholder="Group name (e.g. backend)" aria-label="Group name" />
            <input type="text" value={grpFolders} onChange={(e) => setGrpFolders(e.target.value)} placeholder="Folders comma-separated (e.g. src, tests)" aria-label="Group folders" />
            <input type="text" value={grpCtx} onChange={(e) => setGrpCtx(e.target.value)} placeholder="Optional context note" aria-label="Group context" />
            <button type="submit" className="harness-btn" disabled={anyLoading}>Save group</button>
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

        <article className="harness-card harness-wide">
          <h3>Live OTLP &amp; Adaptive Insights</h3>
          {otel.error && <p className="harness-err" role="alert">{otel.error}</p>}
          {otel.loading && !otel.data && <p className="harness-muted" role="status">Loading live OTLP telemetry…</p>}
          {otel.data && (
            <>
              <div className="harness-row">
                <span>
                  Spans: <strong>{otel.data.spans_buffered}</strong> ({otel.data.total_spans_ingested} total) ·
                  Metrics: <strong>{otel.data.metrics_ingested}</strong> ·
                  Errors: <strong>{otel.data.error_spans}</strong>
                </span>
                <span className="harness-muted">
                  <code>{otel.data.otlp_endpoint}/v1/traces</code> (header <code>{otel.data.header_name}</code>)
                </span>
              </div>
              {otel.data.optimizations.length > 0 ? (
                <ul className="harness-list">
                  {otel.data.optimizations.map((opt, idx) => (
                    <li key={`${opt.kind}-${idx}`}>
                      <strong>{opt.kind}</strong>: {opt.summary} <span className="harness-muted">{opt.action}</span>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="harness-muted">
                  {otel.data.spans_buffered === 0
                    ? 'No live OTLP spans ingested yet. Run `trio otel` for Claude Code / Codex setup env vars.'
                    : 'No adaptive optimization triggers on current live spans.'}
                </p>
              )}
              {otel.data.tools.length > 0 && (
                <p className="harness-muted">
                  Top tools: {otel.data.tools.slice(0, 5).map((t) => `${t.name} (${t.calls}x, ${t.avg_duration_ms}ms${t.errors ? `, ${t.errors} err` : ''})`).join(' · ')}
                </p>
              )}
            </>
          )}
        </article>

        <article className="harness-card harness-wide">
          <h3>Codebase Hygiene &amp; Code Map</h3>
          {(hygiene.error || codemap.error) && (
            <p className="harness-err" role="alert">{hygiene.error ?? codemap.error}</p>
          )}
          {(hygiene.loading || codemap.loading) && !hygiene.data && !codemap.data && (
            <p className="harness-muted" role="status">Scanning hygiene and code map…</p>
          )}
          <div className="harness-stats">
            {hygiene.data && (
              <>
                <div><span>Hygiene</span><strong>{hygiene.data.score}/100</strong></div>
                <div><span>High / Warn</span><strong>{hygiene.data.summary.high} / {hygiene.data.summary.warn}</strong></div>
                <div><span>Files</span><strong>{hygiene.data.files_scanned}</strong></div>
              </>
            )}
            {codemap.data && (
              <>
                <div><span>Indexed</span><strong>{codemap.data.total_files}</strong></div>
                <div><span>Symbols</span><strong>{codemap.data.total_symbols}</strong></div>
              </>
            )}
          </div>
          {hygiene.data && hygiene.data.findings.length > 0 && (
            <ul className="harness-list">
              {hygiene.data.findings.slice(0, 5).map((f, idx) => (
                <li key={`${f.category}-${idx}`}>
                  <strong>[{f.severity}] {f.category}</strong> <code>{f.path}</code> — <span className="harness-muted">{f.detail}</span>
                </li>
              ))}
            </ul>
          )}
          {codemap.data && codemap.data.hubs.length > 0 && (
            <p className="harness-muted">
              Top hubs: {codemap.data.hubs.slice(0, 5).map((h) => `${h.path} (in=${h.in_degree}, out=${h.out_degree})`).join(' · ')}
            </p>
          )}
        </article>

        <article className="harness-card harness-wide">
          <h3>Markdown &amp; Diff Inspector</h3>
          <div className="harness-form">
            <select
              value={selectedFile}
              disabled={anyLoading || inspectorBusy || !files.data?.length}
              aria-label="Markdown file"
              onChange={(e) => openMarkdown(e.target.value)}
            >
              <option value="">{files.data?.length ? `Select Markdown (${files.data.length} found)…` : 'No Markdown files found'}</option>
              {(files.data ?? []).map((f) => (
                <option key={f} value={f}>{f}</option>
              ))}
            </select>
            <button type="button" className="harness-btn" disabled={anyLoading || inspectorBusy} onClick={loadDiff}>
              {inspectorBusy ? 'Loading…' : 'View git diff'}
            </button>
          </div>
          {(files.error || inspectorErr) && <p className="harness-err" role="alert">{files.error ?? inspectorErr}</p>}
          {fileView && (
            <div className="harness-doc">
              <p className="harness-muted"><code>{fileView.path}</code> ({fileView.bytes.toLocaleString()} bytes)</p>
              <Markdown text={fileView.content} />
            </div>
          )}
          {diffView && (
            <div className="harness-doc">
              <p className="harness-muted">
                Working tree diff{diffView.truncated ? ' (truncated at 256 KiB)' : ''}
              </p>
              {diffView.stat && <pre className="harness-pre">{diffView.stat}</pre>}
              <pre className="harness-pre">{diffView.diff || 'Clean working tree (no unstaged diff).'}</pre>
            </div>
          )}
        </article>
      </div>
    </section>
  );
}
