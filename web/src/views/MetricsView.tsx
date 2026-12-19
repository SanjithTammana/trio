import { useCallback, useEffect, useRef, useState } from 'react';
import {
  fetchCache,
  fetchOtel,
  fetchSpend,
  fetchStorage,
  type CacheReport,
  type OtelReport,
  type SpendReport,
  type StorageReport,
} from '../api';
import { fmtBytes, fmtPct, initCard, runCard, type CardState } from './shared';

export function MetricsView({ room }: { room: string }) {
  const [spend, setSpend] = useState<CardState<SpendReport>>(initCard);
  const [cache, setCache] = useState<CardState<CacheReport>>(initCard);
  const [otel, setOtel] = useState<CardState<OtelReport>>(initCard);
  const [storage, setStorage] = useState<CardState<StorageReport>>(initCard);

  const loadAcRef = useRef<AbortController | null>(null);

  const load = useCallback(async () => {
    loadAcRef.current?.abort();
    const ac = new AbortController();
    loadAcRef.current = ac;
    setSpend((p) => ({ ...p, loading: true, error: null }));
    setCache((p) => ({ ...p, loading: true, error: null }));
    setOtel((p) => ({ ...p, loading: true, error: null }));
    setStorage((p) => ({ ...p, loading: true, error: null }));
    const fast = runCard(fetchOtel, setOtel, ac.signal);
    await Promise.all([
      runCard(fetchSpend, setSpend, ac.signal),
      runCard(fetchCache, setCache, ac.signal),
    ]);
    if (!ac.signal.aborted) {
      await Promise.all([runCard(fetchStorage, setStorage, ac.signal), fast]);
    }
  }, []);

  useEffect(() => {
    void load();
    return () => { loadAcRef.current?.abort(); };
  }, [load, room]);

  const loading = spend.loading || cache.loading || otel.loading || storage.loading;

  return (
    <section className="view-pane" aria-label="Metrics and OTLP">
      <div className="harness-head">
        <div>
          <h2>Metrics &amp; OTLP</h2>
          <p className="harness-sub">
            Token spend, cache hit rate, shared worktree storage
            {storage.data ? <> (<strong>{fmtBytes(storage.data.total_bytes)}</strong>)</> : null}, and live OTLP telemetry for <code>{room}</code>.
          </p>
        </div>
        <button type="button" className="harness-btn" disabled={loading} onClick={() => void load()}>
          {loading ? 'Refreshing…' : 'Refresh'}
        </button>
      </div>

      <div className="harness-grid">
        <article className="harness-card">
          <h3>Spend &amp; Cache Efficiency</h3>
          {spend.error && <p className="harness-err" role="alert">{spend.error}</p>}
          {spend.data ? (
            <>
              <div className="harness-stats">
                <div><span>Cost</span><strong>${spend.data.total_cost_usd.toFixed(4)}</strong></div>
                <div><span>Runs</span><strong>{spend.data.total_runs} ({spend.data.total_failed_runs} failed)</strong></div>
                <div><span>Cache Hit</span><strong>{fmtPct(spend.data.cache_hit_ratio)}</strong></div>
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
                        <td>{fmtPct(a.cache_hit_ratio)}</td>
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
      </div>
    </section>
  );
}
