import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  createWorktree,
  fetchGitDiff,
  fetchLspStatus,
  fetchMarkdownFile,
  fetchMarkdownList,
  fetchPrStatus,
  fetchWorktrees,
  pruneWorktrees,
  saveSourceFile,
  type DiffView,
  type LspServerStatus,
  type PrStatus,
  type WorktreesResponse,
} from '../api';
import { CodeEditor } from '../components/CodeEditor';
import { TerminalPane } from '../components/TerminalPane';
import { Markdown } from '../Detail';
import { LspConnection, lspLangForPath, type LspDiagnostic } from '../lspClient';
import { initCard, runCard, type CardState } from './shared';

type OpenTab = {
  path: string;
  content: string;
  saved: string;
  bytes: number;
};

type ToolTab = 'terminal' | 'problems' | 'worktrees' | 'diff' | 'pr';

export function FilesPage({
  room,
  token,
  initialFile,
}: {
  room: string;
  token: string;
  initialFile?: string;
}) {
  const [files, setFiles] = useState<CardState<string[]>>(initCard);
  const [pr, setPr] = useState<CardState<PrStatus>>(initCard);
  const [wt, setWt] = useState<CardState<WorktreesResponse>>(initCard);
  const [lspServers, setLspServers] = useState<LspServerStatus[]>([]);
  const [filter, setFilter] = useState('');
  const [tabs, setTabs] = useState<OpenTab[]>([]);
  const [activePath, setActivePath] = useState('');
  const [previewMd, setPreviewMd] = useState(false);
  const [saving, setSaving] = useState(false);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [errMsg, setErrMsg] = useState<string | null>(null);

  const [toolOpen, setToolOpen] = useState(true);
  const [toolTab, setToolTab] = useState<ToolTab>('worktrees');
  const [termCwd, setTermCwd] = useState('');
  const [diffView, setDiffView] = useState<DiffView | null>(null);
  const [diffBusy, setDiffBusy] = useState(false);
  const [newWtName, setNewWtName] = useState('');
  const [wtBusy, setWtBusy] = useState(false);

  const [diagMap, setDiagMap] = useState<Record<string, LspDiagnostic[]>>({});
  const [jumpToLine, setJumpToLine] = useState<{ line: number; col?: number; seq: number } | null>(null);
  const lspConnsRef = useRef<Map<string, LspConnection>>(new Map());
  const [activeLspConn, setActiveLspConn] = useState<LspConnection | null>(null);

  const loadAcRef = useRef<AbortController | null>(null);

  const loadMeta = useCallback(async () => {
    loadAcRef.current?.abort();
    const ac = new AbortController();
    loadAcRef.current = ac;
    setFiles((p) => ({ ...p, loading: true, error: null }));
    setPr((p) => ({ ...p, loading: true, error: null }));
    setWt((p) => ({ ...p, loading: true, error: null }));
    await Promise.all([
      runCard((sig) => fetchMarkdownList(sig).then((r) => r.files), setFiles, ac.signal),
      runCard(fetchWorktrees, setWt, ac.signal),
      fetchLspStatus(ac.signal).then(setLspServers).catch(() => {}),
    ]);
    if (!ac.signal.aborted) {
      await runCard(fetchPrStatus, setPr, ac.signal);
    }
  }, []);

  useEffect(() => {
    void loadMeta();
    return () => { loadAcRef.current?.abort(); };
  }, [loadMeta, room]);

  useEffect(() => {
    const conns = lspConnsRef.current;
    return () => {
      for (const c of conns.values()) c.dispose();
      conns.clear();
    };
  }, [room]);

  const roomRoot = useMemo(() => wt.data?.cache?.room, [wt.data]);

  const activeLang = useMemo(() => (activePath ? lspLangForPath(activePath) : null), [activePath]);
  const activeServer = useMemo(
    () => (activeLang ? lspServers.find((s) => s.lang === activeLang) ?? null : null),
    [activeLang, lspServers],
  );

  useEffect(() => {
    if (!activeLang || !activeServer?.available || !token) {
      setActiveLspConn(null);
      return;
    }
    let conn = lspConnsRef.current.get(activeLang);
    if (!conn) {
      conn = new LspConnection(token, activeLang, roomRoot, (relPath, items) => {
        setDiagMap((prev) => ({ ...prev, [relPath]: items }));
      });
      lspConnsRef.current.set(activeLang, conn);
    }
    setActiveLspConn(conn);
  }, [activeLang, activeServer?.available, token, roomRoot]);

  const filteredFiles = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const list = files.data ?? [];
    if (!q) return list;
    return list.filter((f) => f.toLowerCase().includes(q));
  }, [files.data, filter]);

  const activeTab = useMemo(
    () => tabs.find((t) => t.path === activePath) ?? null,
    [tabs, activePath],
  );
  const isDirty = Boolean(activeTab && activeTab.content !== activeTab.saved);
  const isMarkdown = Boolean(activeTab && activeTab.path.toLowerCase().endsWith('.md'));

  const openFile = useCallback(async (relPath: string, jumpLine?: number) => {
    if (!relPath) return;
    setErrMsg(null);
    setStatusMsg(null);
    setPreviewMd(false);
    const existing = tabs.find((t) => t.path === relPath);
    if (existing) {
      setActivePath(relPath);
      if (jumpLine !== undefined) {
        setJumpToLine((prev) => ({ line: jumpLine, col: 0, seq: (prev?.seq ?? 0) + 1 }));
      }
      return;
    }
    try {
      const fv = await fetchMarkdownFile(relPath);
      setTabs((prev) =>
        prev.some((t) => t.path === fv.path)
          ? prev
          : [...prev, { path: fv.path, content: fv.content, saved: fv.content, bytes: fv.bytes }],
      );
      setActivePath(fv.path);
      if (jumpLine !== undefined) {
        setJumpToLine((prev) => ({ line: jumpLine, col: 0, seq: (prev?.seq ?? 0) + 1 }));
      }
    } catch (e) {
      setErrMsg(e instanceof Error ? e.message : String(e));
    }
  }, [tabs]);

  useEffect(() => {
    if (initialFile) void openFile(initialFile);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialFile]);

  const closeTab = (path: string) => {
    setTabs((prev) => {
      const next = prev.filter((t) => t.path !== path);
      if (activePath === path) {
        setActivePath(next.length ? next[next.length - 1].path : '');
      }
      return next;
    });
  };

  const updateActiveContent = (next: string) => {
    setTabs((prev) => prev.map((t) => (t.path === activePath ? { ...t, content: next } : t)));
  };

  const saveActive = useCallback(async () => {
    if (!activeTab || saving) return;
    setSaving(true);
    setErrMsg(null);
    setStatusMsg(null);
    try {
      const saved = await saveSourceFile(token, activeTab.path, activeTab.content);
      setTabs((prev) =>
        prev.map((t) =>
          t.path === saved.path
            ? { ...t, saved: saved.content, bytes: saved.bytes }
            : t,
        ),
      );
      setStatusMsg(`Saved ${saved.path} (${saved.bytes.toLocaleString()} bytes).`);
    } catch (e) {
      setErrMsg(e instanceof Error ? e.message : String(e));
    } finally {
      setSaving(false);
    }
  }, [activeTab, saving, token]);

  const loadDiff = async () => {
    setToolOpen(true);
    setToolTab('diff');
    setDiffBusy(true);
    setErrMsg(null);
    try {
      const dv = await fetchGitDiff();
      setDiffView(dv);
    } catch (e) {
      setErrMsg(e instanceof Error ? e.message : String(e));
    } finally {
      setDiffBusy(false);
    }
  };

  const onCreateWt = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = newWtName.trim();
    if (!name || wtBusy) return;
    setWtBusy(true);
    setErrMsg(null);
    try {
      const res = await createWorktree(token, name);
      setWt((prev) => ({
        data: { worktrees: res.worktrees, cache: prev.data?.cache ?? null },
        error: null,
        loading: false,
      }));
      setNewWtName('');
      setStatusMsg(`Created thin worktree trio-wt/${name}.`);
    } catch (err) {
      setErrMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setWtBusy(false);
    }
  };

  const onPruneWt = async () => {
    if (wtBusy) return;
    setWtBusy(true);
    setErrMsg(null);
    try {
      const res = await pruneWorktrees(token);
      setWt((prev) => ({
        data: { worktrees: res.worktrees, cache: prev.data?.cache ?? null },
        error: null,
        loading: false,
      }));
      setStatusMsg('Pruned stale worktrees.');
    } catch (err) {
      setErrMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setWtBusy(false);
    }
  };

  const dirtySet = useMemo(
    () => new Set(tabs.filter((t) => t.content !== t.saved).map((t) => t.path)),
    [tabs],
  );

  const allDiagnostics = useMemo(
    () => Object.values(diagMap).flat().sort((a, b) => a.path.localeCompare(b.path) || a.line - b.line),
    [diagMap],
  );

  return (
    <section className="view-pane ide-pane" aria-label="Files and IDE">
      <div className="ide-shell">
        <div className="ide-main">
          <aside className="ide-tree" aria-label="Project files">
            <div className="ide-tree-head">
              <span className="sb-label" style={{ padding: 0 }}>Project ({files.data?.length ?? 0})</span>
              <button type="button" className="harness-badge harness-toggle" onClick={() => void loadMeta()}>
                ↻
              </button>
            </div>
            <input
              type="text"
              className="files-filter"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="Filter files…"
              aria-label="Filter files"
            />
            <div className="files-list ide-files-list" aria-label="Source files">
              {filteredFiles.length === 0 ? (
                <p className="harness-muted">{files.loading ? 'Scanning repo…' : 'No matching files.'}</p>
              ) : (
                filteredFiles.map((f) => (
                  <button
                    key={f}
                    type="button"
                    className={activePath === f ? 'on' : ''}
                    onClick={() => void openFile(f)}
                    title={f}
                  >
                    {dirtySet.has(f) ? '● ' : ''}{f}
                  </button>
                ))
              )}
            </div>
          </aside>

          <div className="ide-editor-col">
            <div className="ide-tabs" role="tablist" aria-label="Open files">
              {tabs.map((t) => {
                const dirty = t.content !== t.saved;
                const base = t.path.split('/').pop() ?? t.path;
                return (
                  <div
                    key={t.path}
                    className={`ide-tab ${t.path === activePath ? 'on' : ''}`}
                    title={t.path}
                  >
                    <button type="button" role="tab" aria-selected={t.path === activePath} onClick={() => setActivePath(t.path)}>
                      {dirty ? '● ' : ''}{base}
                    </button>
                    <button type="button" className="ide-tab-x" aria-label={`Close ${base}`} onClick={() => closeTab(t.path)}>×</button>
                  </div>
                );
              })}
              <div className="ide-tabs-actions">
                {activeLang && (
                  <span
                    className="harness-badge"
                    title={activeServer?.available ? `Connected to ${activeServer.binary}` : `Install: ${activeServer?.install_hint ?? ''}`}
                  >
                    LSP: {activeServer?.available ? activeServer.binary : 'off'}
                  </span>
                )}
                {activeTab && isMarkdown && (
                  <button type="button" className="harness-badge harness-toggle" onClick={() => setPreviewMd((v) => !v)}>
                    {previewMd ? 'Edit' : 'Preview'}
                  </button>
                )}
                {activeTab && (
                  <button
                    type="button"
                    className="harness-badge harness-toggle"
                    disabled={saving || !isDirty}
                    onClick={() => void saveActive()}
                  >
                    {saving ? 'Saving…' : isDirty ? 'Save (Ctrl+S)' : 'Saved'}
                  </button>
                )}
              </div>
            </div>

            {errMsg && <p className="harness-err ide-banner" role="alert">{errMsg}</p>}
            {statusMsg && <p className="harness-muted ide-banner" role="status">{statusMsg}</p>}

            <div className="ide-editor-stage">
              {activeTab ? (
                isMarkdown && previewMd ? (
                  <div className="ide-md-preview">
                    <Markdown text={activeTab.content} />
                  </div>
                ) : (
                  <CodeEditor
                    path={activeTab.path}
                    value={activeTab.content}
                    onChange={updateActiveContent}
                    onSave={() => void saveActive()}
                    lsp={activeLspConn}
                    diagnostics={diagMap[activeTab.path] ?? []}
                    jumpToLine={jumpToLine}
                    onNavigate={(targetPath, targetLine) => void openFile(targetPath, targetLine)}
                  />
                )
              ) : (
                <div className="ide-empty">
                  <p><strong>{room}</strong> — Lightweight CodeMirror 6 IDE</p>
                  <p className="harness-muted">Select any file on the left to edit with syntax highlighting, LSP diagnostics, <code>F12</code> / <code>Ctrl+Click</code> go-to-definition, and atomic save (<code>Ctrl+S</code>).</p>
                </div>
              )}
            </div>
          </div>
        </div>

        <div className={`ide-bottom ${toolOpen ? 'open' : ''}`}>
          <div className="ide-tool-tabs">
            <button type="button" className={toolTab === 'terminal' && toolOpen ? 'on' : ''} onClick={() => { setToolTab('terminal'); setToolOpen(true); }}>
              Terminal
            </button>
            <button type="button" className={toolTab === 'problems' && toolOpen ? 'on' : ''} onClick={() => { setToolTab('problems'); setToolOpen(true); }}>
              Problems ({allDiagnostics.length})
            </button>
            <button type="button" className={toolTab === 'worktrees' && toolOpen ? 'on' : ''} onClick={() => { setToolTab('worktrees'); setToolOpen(true); }}>
              Worktrees &amp; Caches ({wt.data?.worktrees.length ?? 0})
            </button>
            <button type="button" className={toolTab === 'diff' && toolOpen ? 'on' : ''} onClick={() => void loadDiff()}>
              Git Diff
            </button>
            <button type="button" className={toolTab === 'pr' && toolOpen ? 'on' : ''} onClick={() => { setToolTab('pr'); setToolOpen(true); }}>
              PR &amp; CI {pr.data?.open ? `(#${pr.data.number})` : ''}
            </button>
            <button type="button" className="ide-tool-toggle" onClick={() => setToolOpen((v) => !v)} aria-label="Toggle bottom tool window">
              {toolOpen ? '▾' : '▸'}
            </button>
          </div>

          {toolOpen && (
            <div className="ide-tool-body">
              {toolTab === 'terminal' && (
                <TerminalPane
                  token={token}
                  worktrees={wt.data?.worktrees ?? []}
                  activeCwd={termCwd}
                  onChangeCwd={setTermCwd}
                />
              )}

              {toolTab === 'problems' && (
                allDiagnostics.length === 0 ? (
                  <p className="harness-muted">
                    No diagnostics reported. Installed LSP servers:{' '}
                    {lspServers.filter((s) => s.available).map((s) => s.binary).join(', ') || 'none detected'}.
                  </p>
                ) : (
                  <ul className="ide-problems-list">
                    {allDiagnostics.map((d, i) => (
                      <li key={`${d.path}:${d.line}:${d.character}:${i}`}>
                        <button
                          type="button"
                          onClick={() => void openFile(d.path, d.line)}
                        >
                          <span className={`ide-diag-sev sev-${d.severity}`}>{d.severity}</span>
                          <code className="ide-diag-loc">{d.path}:{d.line + 1}:{d.character + 1}</code>
                          <span className="ide-diag-msg">{d.message}</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                )
              )}

              {toolTab === 'worktrees' && (
                <div className="harness-grid">
                  <div>
                    <form className="harness-form" onSubmit={(e) => void onCreateWt(e)} style={{ marginBottom: 8 }}>
                      <input
                        type="text"
                        value={newWtName}
                        onChange={(e) => setNewWtName(e.target.value)}
                        placeholder="New thin worktree (e.g. exp-fast)"
                        aria-label="Worktree name"
                      />
                      <button type="submit" className="harness-btn" disabled={wtBusy || !newWtName.trim()}>Create</button>
                      <button type="button" className="harness-btn" disabled={wtBusy} onClick={() => void onPruneWt()}>Prune</button>
                    </form>
                    <ul className="harness-list">
                      {(wt.data?.worktrees ?? []).map((w) => (
                        <li key={w.path}>
                          <div className="harness-row">
                            <span><strong>{w.branch}</strong> {w.is_main && <span className="harness-badge">main</span>}</span>
                            <code className="harness-muted">{w.head}</code>
                          </div>
                          <div className="harness-path">{w.path}</div>
                        </li>
                      ))}
                    </ul>
                  </div>
                  <div>
                    <p className="harness-muted" style={{ marginTop: 0 }}>
                      Shared dependency stores (zero duplicate downloads across worktrees):
                    </p>
                    <ul className="harness-list">
                      {(wt.data?.cache?.entries ?? []).map((e) => (
                        <li key={e.env}>
                          <div className="harness-row">
                            <code>{e.env}</code>
                            <span className="harness-badge">{e.exists ? 'ready' : 'on-demand'}</span>
                          </div>
                          <div className="harness-path">{e.path}</div>
                        </li>
                      ))}
                    </ul>
                  </div>
                </div>
              )}

              {toolTab === 'diff' && (
                diffBusy ? (
                  <p className="harness-muted">Loading working-tree diff…</p>
                ) : diffView ? (
                  <>
                    {diffView.stat && <pre className="harness-pre">{diffView.stat}</pre>}
                    <pre className="harness-pre">{diffView.diff || 'Clean working tree (no unstaged diff).'}</pre>
                  </>
                ) : (
                  <p className="harness-muted">Click <strong>Git Diff</strong> to inspect working-tree changes.</p>
                )
              )}

              {toolTab === 'pr' && (
                pr.error ? (
                  <p className="harness-err">{pr.error}</p>
                ) : pr.data ? (
                  pr.data.open ? (
                    <div className="harness-row">
                      <span><strong>#{pr.data.number}</strong> {pr.data.title} <span className="harness-badge">{pr.data.state}</span></span>
                      <span className="harness-muted">
                        CI: {pr.data.ci.passed} pass · {pr.data.ci.failed} fail · {pr.data.ci.pending} pending
                      </span>
                    </div>
                  ) : (
                    <p className="harness-muted">No open PR for branch <code>{pr.data.branch}</code>.</p>
                  )
                ) : (
                  <p className="harness-muted">Checking GitHub PR status…</p>
                )
              )}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
