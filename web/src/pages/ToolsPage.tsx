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

const INSTALL_HINTS: Record<string, string> = {
  rg: 'winget install BurntSushi.ripgrep.MSVC',
  fd: 'winget install sharkdp.fd',
  'ast-grep': 'cargo install ast-grep',
  biome: 'npm i -g @biomejs/biome',
  oxlint: 'npm i -g oxlint',
  ruff: 'uv tool install ruff',
  gitleaks: 'winget install Gitleaks.Gitleaks',
  'osv-scanner': 'winget install Google.OSVScanner',
  opengrep: 'pipx install opengrep',
  trivy: 'winget install AquaSecurity.Trivy',
  'cargo-kani': 'cargo install --locked kani-verifier',
  'cargo-mutants': 'cargo install cargo-mutants',
  hyperfine: 'winget install sharkdp.hyperfine',
  sccache: 'winget install Mozilla.sccache',
  just: 'winget install Casey.Just',
  'agent-desktop': 'npm i -g agent-desktop',
};

export function ToolsPage({
  room,
  token,
  onInstallInTerminal,
}: {
  room: string;
  token: string;
  onInstallInTerminal?: (cmd: string) => void;
}) {
  const [tools, setTools] = useState<CardState<ToolInventory>>(initCard);
  const [automate, setAutomate] = useState<CardState<AutomateReport>>(initCard);
  const [config, setConfig] = useState<CardState<SafeConfig>>(initCard);
  const [toolFilter, setToolFilter] = useState<'all' | 'ready' | 'missing'>('all');
  const [saving, setSaving] = useState(false);
  const [copiedTool, setCopiedTool] = useState<string | null>(null);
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
        <article className="harness-card">
          <h3>Just-In-Time Trait Context Router</h3>
          <form className="harness-form" onSubmit={onResolve}>
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="e.g. security audit gitleaks"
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
              <div className="harness-stats">
                <div><span>Loaded</span><strong>{ctx.est_tokens}/{ctx.budget_tokens}</strong></div>
                <div><span>Saved</span><strong>{ctx.tokens_saved} tok</strong></div>
                <div><span>Included</span><strong>{ctx.included.length}</strong></div>
              </div>
              {ctx.included.length > 0 && (
                <ul className="harness-list">
                  {ctx.included.map((item) => (
                    <li key={`${item.skill}:${item.block ?? 'core'}`}>
                      <code>{item.block ? `${item.skill} :: ${item.block}` : `${item.skill} (core)`}</code>
                      <span className="harness-muted"> · score {item.score}</span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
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
                        <span className="harness-muted">~{s.est_saved_tokens.toLocaleString()} tok</span>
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
          <div className="harness-row" style={{ marginBottom: 10 }}>
            <h3 style={{ margin: 0 }}>Developer Tool Registry</h3>
            <div className="setup-pills">
              {(['all', 'ready', 'missing'] as const).map((f) => (
                <button
                  key={f}
                  type="button"
                  className={`harness-badge harness-toggle ${toolFilter === f ? 'is-on' : ''}`}
                  onClick={() => setToolFilter(f)}
                >
                  {f === 'all'
                    ? `All (${tools.data?.tools.length ?? 0})`
                    : f === 'ready'
                      ? `Ready (${tools.data?.tools.filter((t) => t.installed).length ?? 0})`
                      : `Not installed (${tools.data?.tools.filter((t) => !t.installed).length ?? 0})`}
                </button>
              ))}
            </div>
          </div>
          <p className="harness-muted" style={{ marginTop: 0, marginBottom: 10 }}>
            Optional CLIs on your <code>PATH</code>. Install any tool in one click using the embedded terminal, or disable tools you don&apos;t need.
          </p>
          {tools.error && <p className="harness-err" role="alert">{tools.error}</p>}
          {tools.data ? (
            <div className="tools-grid">
              {tools.data.tools
                .filter((t) => toolFilter === 'all' || (toolFilter === 'ready' ? t.installed : !t.installed))
                .map((t) => {
                  const cmd = INSTALL_HINTS[t.name] ?? t.install_hint ?? '';
                  return (
                    <div key={t.name} className="tool-tile">
                      <div className="harness-row">
                        <span><strong>{t.name}</strong></span>
                        <span className={`harness-badge ${!t.enabled ? 'is-off' : t.installed ? 'is-on' : ''}`}>
                          {!t.enabled ? 'disabled' : t.installed ? 'ready' : 'not installed'}
                        </span>
                      </div>
                      <div className="harness-muted" style={{ fontSize: 11 }}>{t.category}</div>
                      <div className="harness-muted">{t.purpose}</div>
                      {!t.installed && cmd && (
                        <div className="tool-install-box">
                          <code className="tool-hint">{cmd}</code>
                          <div className="tool-actions">
                            {onInstallInTerminal && (
                              <button
                                type="button"
                                className="harness-badge harness-toggle is-on"
                                onClick={() => onInstallInTerminal(cmd)}
                              >
                                Install in Terminal
                              </button>
                            )}
                            <button
                              type="button"
                              className="harness-badge harness-toggle"
                              onClick={() => {
                                void navigator.clipboard?.writeText(cmd);
                                setCopiedTool(t.name);
                                window.setTimeout(() => setCopiedTool((c) => (c === t.name ? null : c)), 1400);
                              }}
                            >
                              {copiedTool === t.name ? 'Copied!' : 'Copy'}
                            </button>
                          </div>
                        </div>
                      )}
                      {t.installed && (
                        <div className="tool-actions">
                          <button
                            type="button"
                            disabled={saving || !config.data}
                            className="harness-badge harness-toggle"
                            onClick={() => void toggleTool(t.name, !t.enabled)}
                          >
                            {t.enabled ? 'Disable' : 'Enable'}
                          </button>
                        </div>
                      )}
                    </div>
                  );
                })}
            </div>
          ) : (
            !tools.error && <p className="harness-muted">Probing tool catalog…</p>
          )}
        </article>
      </div>
    </section>
  );
}
