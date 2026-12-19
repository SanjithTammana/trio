import { useCallback, useEffect, useRef, useState } from 'react';
import {
  fetchGitDiff,
  fetchMarkdownFile,
  fetchMarkdownList,
  fetchPrStatus,
  type DiffView,
  type FileView,
  type PrStatus,
} from '../api';
import { Markdown } from '../Detail';
import { initCard, runCard, type CardState } from './shared';

export function FilesView({ room }: { room: string }) {
  const [files, setFiles] = useState<CardState<string[]>>(initCard);
  const [pr, setPr] = useState<CardState<PrStatus>>(initCard);
  const [selectedFile, setSelectedFile] = useState('');
  const [fileView, setFileView] = useState<FileView | null>(null);
  const [diffView, setDiffView] = useState<DiffView | null>(null);
  const [inspectorErr, setInspectorErr] = useState<string | null>(null);
  const [inspectorBusy, setInspectorBusy] = useState(false);

  const loadAcRef = useRef<AbortController | null>(null);
  const docAcRef = useRef<AbortController | null>(null);

  const load = useCallback(async () => {
    loadAcRef.current?.abort();
    const ac = new AbortController();
    loadAcRef.current = ac;
    setFiles((p) => ({ ...p, loading: true, error: null }));
    setPr((p) => ({ ...p, loading: true, error: null }));
    await Promise.all([
      runCard((sig) => fetchMarkdownList(sig).then((r) => r.files), setFiles, ac.signal),
      runCard(fetchPrStatus, setPr, ac.signal),
    ]);
  }, []);

  useEffect(() => {
    void load();
    return () => {
      loadAcRef.current?.abort();
      docAcRef.current?.abort();
    };
  }, [load, room]);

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
      .then((fv) => { if (!ac.signal.aborted) setFileView(fv); })
      .catch((err) => {
        if (!ac.signal.aborted) {
          setFileView(null);
          setSelectedFile('');
          setInspectorErr(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => { if (!ac.signal.aborted) setInspectorBusy(false); });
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
      .then((dv) => { if (!ac.signal.aborted) setDiffView(dv); })
      .catch((err) => {
        if (!ac.signal.aborted) {
          setDiffView(null);
          setInspectorErr(err instanceof Error ? err.message : String(err));
        }
      })
      .finally(() => { if (!ac.signal.aborted) setInspectorBusy(false); });
  };

  const loading = files.loading || pr.loading;

  return (
    <section className="view-pane" aria-label="Files and Diff">
      <div className="harness-head">
        <div>
          <h2>Files &amp; Diff</h2>
          <p className="harness-sub">Browse Markdown files, inspect the working tree git diff, and check PR / CI status for <code>{room}</code>.</p>
        </div>
        <div className="harness-form">
          <button type="button" className="harness-btn" disabled={loading || inspectorBusy} onClick={loadDiff}>
            {inspectorBusy ? 'Loading…' : 'View git diff'}
          </button>
          <button type="button" className="harness-btn" disabled={loading} onClick={() => void load()}>
            {loading ? 'Refreshing…' : 'Refresh'}
          </button>
        </div>
      </div>

      <div className="harness-grid">
        <article className="harness-card harness-wide">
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

        <article className="harness-card harness-wide">
          <h3>Markdown &amp; Diff Inspector</h3>
          {(files.error || inspectorErr) && <p className="harness-err" role="alert">{files.error ?? inspectorErr}</p>}
          <div className="files-split">
            <div className="files-list" aria-label="Markdown files">
              {(files.data ?? []).length === 0 ? (
                <p className="harness-muted">{files.loading ? 'Scanning files…' : 'No Markdown files found.'}</p>
              ) : (
                (files.data ?? []).map((f) => (
                  <button
                    key={f}
                    type="button"
                    className={selectedFile === f ? 'on' : ''}
                    onClick={() => openMarkdown(f)}
                    title={f}
                  >
                    {f}
                  </button>
                ))
              )}
            </div>
            <div style={{ minWidth: 0 }}>
              {fileView ? (
                <div>
                  <p className="harness-muted"><code>{fileView.path}</code> ({fileView.bytes.toLocaleString()} bytes)</p>
                  <Markdown text={fileView.content} />
                </div>
              ) : diffView ? (
                <div>
                  <p className="harness-muted">
                    Working tree diff{diffView.truncated ? ' (truncated at 256 KiB)' : ''}
                  </p>
                  {diffView.stat && <pre className="harness-pre">{diffView.stat}</pre>}
                  <pre className="harness-pre">{diffView.diff || 'Clean working tree (no unstaged diff).'}</pre>
                </div>
              ) : (
                <p className="harness-muted">Select a Markdown file on the left or click <strong>View git diff</strong>.</p>
              )}
            </div>
          </div>
        </article>
      </div>
    </section>
  );
}
