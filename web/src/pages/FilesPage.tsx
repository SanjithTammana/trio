import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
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

export function FilesPage({ room, initialFile }: { room: string; initialFile?: string }) {
  const [files, setFiles] = useState<CardState<string[]>>(initCard);
  const [pr, setPr] = useState<CardState<PrStatus>>(initCard);
  const [filter, setFilter] = useState('');
  const [selectedFile, setSelectedFile] = useState('');
  const [fileView, setFileView] = useState<FileView | null>(null);
  const [diffView, setDiffView] = useState<DiffView | null>(null);
  const [rawMd, setRawMd] = useState(false);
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

  useEffect(() => {
    if (initialFile) openFile(initialFile);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialFile]);

  const filteredFiles = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const list = files.data ?? [];
    if (!q) return list;
    return list.filter((f) => f.toLowerCase().includes(q));
  }, [files.data, filter]);

  const openFile = (relPath: string) => {
    setSelectedFile(relPath);
    setRawMd(false);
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

  const isMarkdown = fileView ? fileView.path.toLowerCase().endsWith('.md') : false;
  const codeLines = useMemo(
    () => (fileView ? fileView.content.replace(/\r\n/g, '\n').split('\n') : []),
    [fileView],
  );
  const loading = files.loading || pr.loading;

  return (
    <section className="view-pane" aria-label="Files and IDE">
      <div className="harness-head">
        <div>
          <h2>Files &amp; IDE</h2>
          <p className="harness-sub">
            Built-in code browser, Markdown preview, and working-tree diff for <code>{room}</code>
            {files.data ? <> · <strong>{files.data.length}</strong> files</> : null}.
          </p>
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
          <div className="harness-row">
            <h3 style={{ margin: 0 }}>GitHub PR &amp; CI</h3>
            {pr.data && pr.data.open && <span className="harness-badge">{pr.data.state}</span>}
          </div>
          {pr.error && <p className="harness-err" role="alert">{pr.error}</p>}
          {pr.data ? (
            pr.data.open ? (
              <div className="harness-row" style={{ marginTop: 8 }}>
                <span><strong>#{pr.data.number}</strong> {pr.data.title}</span>
                <span className="harness-muted">
                  CI: {pr.data.ci.passed} pass · {pr.data.ci.failed} fail · {pr.data.ci.pending} pending
                  {pr.data.review_decision ? ` · ${pr.data.review_decision}` : ''}
                </span>
              </div>
            ) : (
              <p className="harness-muted">No open PR for branch <code>{pr.data.branch}</code>.</p>
            )
          ) : (
            !pr.error && <p className="harness-muted">Checking GitHub PR status…</p>
          )}
        </article>

        <article className="harness-card harness-wide">
          <div className="harness-row" style={{ marginBottom: 10 }}>
            <h3 style={{ margin: 0 }}>Code &amp; Diff Inspector</h3>
            {fileView && isMarkdown && (
              <button
                type="button"
                className="harness-badge harness-toggle"
                onClick={() => setRawMd((v) => !v)}
              >
                {rawMd ? 'Preview Markdown' : 'View raw source'}
              </button>
            )}
          </div>
          {(files.error || inspectorErr) && <p className="harness-err" role="alert">{files.error ?? inspectorErr}</p>}
          <div className="files-split">
            <div className="files-sidebar">
              <input
                type="text"
                className="files-filter"
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
                placeholder="Filter files…"
                aria-label="Filter files"
              />
              <div className="files-list" aria-label="Source files">
                {filteredFiles.length === 0 ? (
                  <p className="harness-muted">{files.loading ? 'Scanning repo…' : 'No matching files.'}</p>
                ) : (
                  filteredFiles.map((f) => (
                    <button
                      key={f}
                      type="button"
                      className={selectedFile === f ? 'on' : ''}
                      onClick={() => openFile(f)}
                      title={f}
                    >
                      {f}
                    </button>
                  ))
                )}
              </div>
            </div>

            <div className="files-body">
              {fileView ? (
                <>
                  <div className="harness-row" style={{ marginBottom: 8 }}>
                    <code>{fileView.path}</code>
                    <span className="harness-muted">{codeLines.length} lines · {fileView.bytes.toLocaleString()} bytes</span>
                  </div>
                  {isMarkdown && !rawMd ? (
                    <Markdown text={fileView.content} />
                  ) : (
                    <div className="code-viewer" role="region" aria-label={fileView.path}>
                      {codeLines.map((line, i) => (
                        <div key={i} className="code-line">
                          <span className="code-ln">{i + 1}</span>
                          <span className="code-txt">{line || ' '}</span>
                        </div>
                      ))}
                    </div>
                  )}
                </>
              ) : diffView ? (
                <>
                  <p className="harness-muted" style={{ marginTop: 0 }}>
                    Working tree diff{diffView.truncated ? ' (truncated at 256 KiB)' : ''}
                  </p>
                  {diffView.stat && <pre className="harness-pre">{diffView.stat}</pre>}
                  <pre className="harness-pre">{diffView.diff || 'Clean working tree (no unstaged diff).'}</pre>
                </>
              ) : (
                <p className="harness-muted">Select any source file on the left to inspect it, or click <strong>View git diff</strong>.</p>
              )}
            </div>
          </div>
        </article>
      </div>
    </section>
  );
}
