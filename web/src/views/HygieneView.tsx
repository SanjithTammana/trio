import { useCallback, useEffect, useRef, useState } from 'react';
import {
  fetchCodeMap,
  fetchHandoff,
  fetchHygiene,
  type CodeMapOverview,
  type HygieneReport,
} from '../api';
import { initCard, runCard, type CardState } from './shared';

export function HygieneView({ room }: { room: string }) {
  const [hygiene, setHygiene] = useState<CardState<HygieneReport>>(initCard);
  const [codemap, setCodemap] = useState<CardState<CodeMapOverview>>(initCard);
  const [handoffMsg, setHandoffMsg] = useState<string | null>(null);
  const loadAcRef = useRef<AbortController | null>(null);

  const load = useCallback(async () => {
    loadAcRef.current?.abort();
    const ac = new AbortController();
    loadAcRef.current = ac;
    setHygiene((p) => ({ ...p, loading: true, error: null }));
    setCodemap((p) => ({ ...p, loading: true, error: null }));
    await Promise.all([
      runCard(fetchHygiene, setHygiene, ac.signal),
      runCard(fetchCodeMap, setCodemap, ac.signal),
    ]);
  }, []);

  useEffect(() => {
    void load();
    return () => { loadAcRef.current?.abort(); };
  }, [load, room]);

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

  const loading = hygiene.loading || codemap.loading;

  return (
    <section className="view-pane" aria-label="Hygiene and Code Map">
      <div className="harness-head">
        <div>
          <h2>Hygiene &amp; Code Map</h2>
          <p className="harness-sub">
            Codebase cleanliness score, dead/unused hints, symbol graph hubs, and handoff export for <code>{room}</code>.
            {handoffMsg ? <> · <span role="status">{handoffMsg}</span></> : null}
          </p>
        </div>
        <div className="harness-form">
          <button type="button" className="harness-btn" onClick={() => void copyHandoff()}>
            Copy handoff
          </button>
          <button type="button" className="harness-btn" disabled={loading} onClick={() => void load()}>
            {loading ? 'Refreshing…' : 'Refresh'}
          </button>
        </div>
      </div>

      <div className="harness-grid">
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
              {hygiene.data.findings.slice(0, 12).map((f, idx) => (
                <li key={`${f.category}-${idx}`}>
                  <strong>[{f.severity}] {f.category}</strong> <code>{f.path}</code> — <span className="harness-muted">{f.detail}</span>
                </li>
              ))}
            </ul>
          )}
          {codemap.data && codemap.data.hubs.length > 0 && (
            <p className="harness-muted">
              Top hubs: {codemap.data.hubs.slice(0, 8).map((h) => `${h.path} (in=${h.in_degree}, out=${h.out_degree})`).join(' · ')}
            </p>
          )}
        </article>
      </div>
    </section>
  );
}
