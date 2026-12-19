import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  createJjWorkspace,
  createWorktree,
  fetchDiffFiles,
  fetchExtensions,
  fetchGitDiff,
  fetchLspStatus,
  fetchMarkdownFile,
  fetchMarkdownList,
  fetchPrStatus,
  fetchWorktrees,
  openInExternalIde,
  pruneWorktrees,
  saveSourceFile,
  type DiffFileEntry,
  type DiffView,
  type ExternalIde,
  type LspServerStatus,
  type PrStatus,
  type RunConfig,
  type WorktreesResponse,
} from '../api';
import { CodeEditor } from '../components/CodeEditor';
import { DiffReviewPane } from '../components/DiffReviewPane';
import { QuickOpenModal } from '../components/QuickOpenModal';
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
  onSendToChat,
}: {
  room: string;
  token: string;
  initialFile?: string;
  onSendToChat?: (text: string) => void;
}) {
  const [files, setFiles] = useState<CardState<string[]>>(initCard);
  const [pr, setPr] = useState<CardState<PrStatus>>(initCard);
  const [wt, setWt] = useState<CardState<WorktreesResponse>>(initCard);
  const [lspServers, setLspServers] = useState<LspServerStatus[]>([]);
  const [runConfigs, setRunConfigs] = useState<RunConfig[]>([]);
  const [externalIdes, setExternalIdes] = useState<ExternalIde[]>([]);
  const [filter, setFilter] = useState('');
  const [tabs, setTabs] = useState<OpenTab[]>([]);
  const [activePath, setActivePath] = useState('');
  const [splitPath, setSplitPath] = useState('');
  const [previewMd, setPreviewMd] = useState(false);
  const [saving, setSaving] = useState(false);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [errMsg, setErrMsg] = useState<string | null>(null);
  const [quickOpen, setQuickOpen] = useState(false);

  const [toolOpen, setToolOpen] = useState(true);
  const [toolTab, setToolTab] = useState<ToolTab>('worktrees');
  const [termCwd, setTermCwd] = useState('');
  const [pendingCmd, setPendingCmd] = useState<{ cmd: string; seq: number } | null>(null);
  const [diffView, setDiffView] = useState<DiffView | null>(null);
  const [diffFiles, setDiffFiles] = useState<DiffFileEntry[]>([]);
  const [diffBusy, setDiffBusy] = useState(false);
  const [newWtName, setNewWtName] = useState('');
  const [wtBusy, setWtBusy] = useState(false);

  const [diagMap, setDiagMap] = useState<Record<string, LspDiagnostic[]>>({});
  const [jumpToLine, setJumpToLine] = useState<{ line: number; col?: number; seq: number } | null>(null);
  const lspConnsRef = useRef<Map<string, LspConnection>>(new Map());
  const [activeLspConn, setActiveLspConn] = useState<LspConnection | null>(null);
  const lastShiftRef = useRef(0);

  const keymapPreset = (typeof localStorage !== 'undefined' && localStorage.getItem('trio_keymap') === 'jetbrains')
    ? 'jetbrains'
    : 'vscode';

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
      fetchExtensions(ac.signal)
        .then((ext) => {
          setRunConfigs(ext.run_configs ?? []);
          setExternalIdes((ext.external_ides ?? []).filter((i) => i.available));
        })
        .catch(() => {}),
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
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'p') {
        e.preventDefault();
        setQuickOpen(true);
        return;
      }
      if (e.key === 'Shift' && !e.repeat) {
        const now = Date.now();
        if (now - lastShiftRef.current < 320) {
          setQuickOpen(true);
          lastShiftRef.current = 0;
        } else {
          lastShiftRef.current = now;
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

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
  const splitTab = useMemo(
    () => (splitPath ? tabs.find((t) => t.path === splitPath) ?? null : null),
    [tabs, splitPath],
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
      if (splitPath === path) {
        setSplitPath('');
      }
      return next;
    });
  };

  const updateTabContent = (path: string, next: string) => {
    setTabs((prev) => prev.map((t) => (t.path === path ? { ...t, content: next } : t)));
  };

  const saveTab = useCallback(async (tab: OpenTab | null) => {
    if (!tab || saving) return;
    setSaving(true);
    setErrMsg(null);
    setStatusMsg(null);
    try {
      const saved = await saveSourceFile(token, tab.path, tab.content);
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
  }, [saving, token]);

  const loadDiff = async () => {
    setToolOpen(true);
    setToolTab('diff');
    setDiffBusy(true);
    setErrMsg(null);
    try {
      const [dv, df] = await Promise.all([
        fetchGitDiff(),
        fetchDiffFiles().catch(() => [] as DiffFileEntry[]),
      ]);
      setDiffView(dv);
      setDiffFiles(df);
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
        data: {
          worktrees: res.worktrees,
          cache: prev.data?.cache ?? null,
          storage_env: prev.data?.storage_env,
        },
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

  const onCreateJj = async () => {
    const name = newWtName.trim();
    if (!name || wtBusy) return;
    setWtBusy(true);
    setErrMsg(null);
    try {
      const res = await createJjWorkspace(token, name);
      setWt((prev) => ({
        data: {
          worktrees: res.worktrees,
          cache: prev.data?.cache ?? null,
          storage_env: prev.data?.storage_env,
        },
        error: null,
        loading: false,
      }));
      setNewWtName('');
      setStatusMsg(`Created Jujutsu workspace jj:${name}.`);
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
        data: {
          worktrees: res.worktrees,
          cache: prev.data?.cache ?? null,
          storage_env: prev.data?.storage_env,
        },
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

  const onRunConfig = (cmd: string) => {
    if (!cmd) return;
    setToolOpen(true);
    setToolTab('terminal');
    setPendingCmd((prev) => ({ cmd, seq: (prev?.seq ?? 0) + 1 }));
    setStatusMsg(`Running: ${cmd}`);
  };

  const onOpenExternal = async (ideId: string) => {
    if (!activeTab) return;
    const err = await openInExternalIde(token, ideId, activeTab.path, 1);
    if (err) setErrMsg(err);
    else setStatusMsg(`Opened ${activeTab.path} in ${ideId}.`);
  };

  const dirtySet = useMemo(
    () => new Set(tabs.filter((t) => t.content !== t.saved).map((t) => t.path)),
    [tabs],
  );

  const allDiagnostics = useMemo(
    () => Object.values(diagMap).flat().sort((a, b) => a.path.localeCompare(b.path) || a.line - b.line),
    [diagMap],
  );

  const storageEnv = wt.data?.storage_env;

  return (
    <section className="view-pane ide-pane" aria-label="Files and IDE">
      <QuickOpenModal
        open={quickOpen}
        files={files.data ?? []}
        onSelect={(p) => void openFile(p)}
        onClose={() => setQuickOpen(false)}
      />

      <div className="ide-shell">
        <div className="ide-main">
          <aside className="ide-tree" aria-label="Project files">
            <div className="ide-tree-head">
              <span className="sb-label" style={{ padding: 0 }}>Project ({files.data?.length ?? 0})</span>
              <div style={{ display: 'flex', gap: 4 }}>
                <button type="button" className="harness-badge harness-toggle" title="Quick Open (Ctrl+P / Shift+Shift)" onClick={() => setQuickOpen(true)}>
                  ⌕
                </button>
                <button type="button" className="harness-badge harness-toggle" onClick={() => void loadMeta()}>
                  ↻
                </button>
              </div>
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
                {runConfigs.length > 0 && (
                  <select
                    className="ide-mini-select"
                    defaultValue=""
                    aria-label="Run configuration"
                    onChange={(e) => {
                      const val = e.target.value;
                      e.target.value = '';
                      onRunConfig(val);
                    }}
                  >
                    <option value="">▶ Run…</option>
                    {runConfigs.map((rc) => (
                      <option key={`${rc.source}:${rc.name}`} value={rc.command}>
                        {rc.name} ({rc.source})
                      </option>
                    ))}
                  </select>
                )}
                {activeTab && externalIdes.length > 0 && (
                  <select
                    className="ide-mini-select"
                    defaultValue=""
                    aria-label="Open in external IDE"
                    onChange={(e) => {
                      const val = e.target.value;
                      e.target.value = '';
                      if (val) void onOpenExternal(val);
                    }}
                  >
                    <option value="">Open in…</option>
                    {externalIdes.map((ide) => (
                      <option key={ide.id} value={ide.id}>{ide.label}</option>
                    ))}
                  </select>
                )}
                {activeTab && (
                  <button
                    type="button"
                    className="harness-badge harness-toggle"
                    onClick={() => setSplitPath((p) => (p ? '' : activeTab.path))}
                    title="Toggle side-by-side split editor"
                  >
                    {splitTab ? 'Unsplit' : 'Split'}
                  </button>
                )}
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
                    onClick={() => void saveTab(activeTab)}
                  >
                    {saving ? 'Saving…' : isDirty ? 'Save (Ctrl+S)' : 'Saved'}
                  </button>
                )}
              </div>
            </div>

            {errMsg && <p className="harness-err ide-banner" role="alert">{errMsg}</p>}
            {statusMsg && <p className="harness-muted ide-banner" role="status">{statusMsg}</p>}

            <div className={`ide-editor-stage ${splitTab ? 'split' : ''}`}>
              {activeTab ? (
                isMarkdown && previewMd ? (
                  <div className="ide-md-preview">
                    <Markdown text={activeTab.content} />
                  </div>
                ) : (
                  <CodeEditor
                    path={activeTab.path}
                    value={activeTab.content}
                    onChange={(next) => updateTabContent(activeTab.path, next)}
                    onSave={() => void saveTab(activeTab)}
                    lsp={activeLspConn}
                    diagnostics={diagMap[activeTab.path] ?? []}
                    jumpToLine={jumpToLine}
                    onNavigate={(targetPath, targetLine) => void openFile(targetPath, targetLine)}
                    keymapPreset={keymapPreset}
                    onSendSelection={onSendToChat ? ({ path, startLine, endLine }) => {
                      const loc = startLine === endLine ? `${path}:L${startLine}` : `${path}:L${startLine}-L${endLine}`;
                      onSendToChat(`@${loc}`);
                    } : undefined}
                  />
                )
              ) : (
                <div className="ide-empty">
                  <p><strong>{room}</strong> — Lightweight CodeMirror 6 IDE</p>
                  <p className="harness-muted">Select any file or press <code>Ctrl+P</code> / <code>Shift+Shift</code>. Edit with LSP diagnostics, <code>F12</code> go-to-definition, <code>Ctrl+Shift+L</code> send selection to Chat, and atomic save (<code>Ctrl+S</code>).</p>
                </div>
              )}

              {splitTab && (
                <div className="ide-split-pane">
                  <div className="ide-split-bar">
                    <code>{splitTab.path}</code>
                    <button type="button" className="ide-tab-x" aria-label="Close split pane" onClick={() => setSplitPath('')}>×</button>
                  </div>
                  <CodeEditor
                    path={splitTab.path}
                    value={splitTab.content}
                    onChange={(next) => updateTabContent(splitTab.path, next)}
                    onSave={() => void saveTab(splitTab)}
                    lsp={activeLspConn}
                    diagnostics={diagMap[splitTab.path] ?? []}
                    onNavigate={(targetPath, targetLine) => void openFile(targetPath, targetLine)}
                    keymapPreset={keymapPreset}
                  />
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
                  pendingCommand={pendingCmd}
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
                    <div className="harness-row" style={{ marginBottom: 6 }}>
                      {storageEnv && (
                        <span className={`harness-badge ${storageEnv.cow_capable ? 'ok' : ''}`}>
                          FS: {storageEnv.fs_type}{storageEnv.cow_capable ? ' (CoW)' : ''}
                        </span>
                      )}
                      {storageEnv && (
                        <span className="harness-badge">
                          jj: {storageEnv.jj_repo ? 'active' : storageEnv.jj_installed ? 'installed' : 'not installed'}
                        </span>
                      )}
                    </div>
                    <form className="harness-form" onSubmit={(e) => void onCreateWt(e)} style={{ marginBottom: 8 }}>
                      <input
                        type="text"
                        value={newWtName}
                        onChange={(e) => setNewWtName(e.target.value)}
                        placeholder="New thin worktree (e.g. exp-fast)"
                        aria-label="Worktree name"
                      />
                      <button type="submit" className="harness-btn" disabled={wtBusy || !newWtName.trim()}>Create</button>
                      {storageEnv?.jj_repo && storageEnv.jj_installed && (
                        <button type="button" className="harness-btn" disabled={wtBusy || !newWtName.trim()} onClick={() => void onCreateJj()}>jj ws</button>
                      )}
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
                ) : diffFiles.length > 0 ? (
                  <DiffReviewPane token={token} files={diffFiles} onSentNote={(m) => setStatusMsg(m)} />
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
