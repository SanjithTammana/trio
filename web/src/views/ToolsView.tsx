import { useCallback, useEffect, useRef, useState } from 'react';
import {
  fetchAutomate,
  fetchConfig,
  fetchContext,
  fetchTools,
  saveConfig,
  type AutomateReport,
  type ContextSlice,
  type SafeConfig,
  type ToolInventory,
} from '../api';
import { initCard, runCard, type CardState } from './shared';

export function ToolsView({ room, token }: { room: string; token: string }) {
  const [tools, setTools] = useState<CardState<ToolInventory>>(initCard);
  const [automate, setAutomate] = useState<CardState<AutomateReport>>(initCard);
  const [config, setConfig] = useState<CardState<SafeConfig>>(initCard);
  const [saving, setSaving] = useState(false);
  const [query, setQuery] = useState('');
  const [budget, setBudget] = useState(4000);
  const [ctx, setCtx] = useState<ContextSlice | null>(null);
  const [ctxError, setCtxError] = useState<string | null>(null);
  const [ctxBusy, setCtxBusy] = useState(false);

  const loadAcRef = useRef<AbortController | null>(null);
  const ctxAcRef = useRef<AbortController | null>(null);

  const load = useCallback(async () => {
    loadAcRef.current?.abort();
    const ac = new AbortController();
    loadAcRef.current = ac;
    setTools((p) => ({ ...p, loading: true, error: null }));
    setAutomate((p) => ({ ...p, loading: true, error: null }));
    setConfig((p) => ({ ...p, loading: true, error: null }));
    await Promise.all([
      runCard(fetchTools, setTools, ac.signal),
      runCard(fetchAutomate, setAutomate, ac.signal),
    ]);
    if (!ac.signal.aborted) {
      await runCard(fetchConfig, setConfig, ac.signal);
    }
  }, []);

  useEffect(() => {
    void load();
    return () => {
      loadAcRef.current?.abort();
      ctxAcRef.current?.abort();
    };
  }, [load, room]);

  const toggleTool = async (name: string, enabled: boolean) => {
    setSaving(true);
    try {
      const res = await saveConfig(token, { toggle_tool: { name, enabled } });
      setConfig({ data: res.config, error: null, loading: false });
      void load();
    } finally {
      setSaving(false);
    }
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
      .then((res) => { if (!ac.signal.aborted) setCtx(res); })
      .catch((err) => {
        if (!ac.signal.aborted) {
          setCtx(null);
          setCtxError(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => { if (!ac.signal.aborted) setCtxBusy(false); });
  };

  const loading = tools.loading || automate.loading || config.loading;

  return (
    <section className="view-pane" aria-label="Tools and MCP">
      <div className="harness-head">
        <div>
          <h2>Tools &amp; MCP</h2>
          <p className="harness-sub">Manage installed developer tools, preview trait context routing, and spot automation opportunities in <code>{room}</code>.</p>
        </div>
        <button type="button" className="harness-btn" disabled={loading} onClick={() => void load()}>
          {loading ? 'Refreshing…' : 'Refresh'}
        </button>
      </div>

      <div className="harness-grid">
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
            <select value={budget} onChange={(e) => setBudget(Number(e.target.value))} aria-label="Token budget">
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
                      onClick={() => void toggleTool(t.name, !t.enabled)}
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
      </div>
    </section>
  );
}
