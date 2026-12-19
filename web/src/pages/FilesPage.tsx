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
import { FileTree } from '../components/FileTree';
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

type EditorPane = {
  id: number;
  tabPaths: string[];
  activePath: string;
};

type ToolTab = 'terminal' | 'problems' | 'worktrees' | 'diff' | 'pr';

export function FilesPage({
  room,
  token,
  initialFile,
  initialRunCmd,
  onSendToChat,
}: {
  room: string;
  token: string;
  initialFile?: string;
  initialRunCmd?: { cmd: string; seq: number } | null;
  onSendToChat?: (text: string) => void;
}) {
  const [files, setFiles] = useState<CardState<string[]>>(initCard);
  const [pr, setPr] = useState<CardState<PrStatus>>(initCard);
  const [wt, setWt] = useState<CardState<WorktreesResponse>>(initCard);
  const [lspServers, setLspServers] = useState<LspServerStatus[]>([]);
  const [runConfigs, setRunConfigs] = useState<RunConfig[]>([]);
  const [externalIdes, setExternalIdes] = useState<ExternalIde[]>([]);
  const [filter, setFilter] = useState('');

  // Shared file buffers across unlimited split panes.
  const [openFiles, setOpenFiles] = useState<Record<string, OpenTab>>({});
  const nextPaneIdRef = useRef(2);
  const [panes, setPanes] = useState<EditorPane[]>([{ id: 1, tabPaths: [], activePath: '' }]);
  const [focusedPaneId, setFocusedPaneId] = useState(1);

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
    if (!initialRunCmd) return;
    setToolOpen(true);
    setToolTab('terminal');
    setPendingCmd({ cmd: initialRunCmd.cmd, seq: initialRunCmd.seq });
    setStatusMsg(`Queued in terminal: ${initialRunCmd.cmd}`);
  }, [initialRunCmd]);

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

  const focusedPane = useMemo(
    () => panes.find((p) => p.id === focusedPaneId) ?? panes[0],
    [panes, focusedPaneId],
  );
  const activePath = focusedPane?.activePath ?? '';
  const activeTab = activePath ? openFiles[activePath] ?? null : null;
  const isDirty = Boolean(activeTab && activeTab.content !== activeTab.saved);
  const isMarkdown = Boolean(activeTab && activeTab.path.toLowerCase().endsWith('.md'));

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

  const openFile = useCallback(async (relPath: string, jumpLine?: number, targetPaneId?: number) => {
    if (!relPath) return;
    setErrMsg(null);
    setStatusMsg(null);
    setPreviewMd(false);
    const paneId = targetPaneId ?? focusedPaneId;

    const attachToPane = (path: string) => {
      setPanes((prev) =>
        prev.map((p) => {
          if (p.id !== paneId) return p;
          const nextTabs = p.tabPaths.includes(path) ? p.tabPaths : [...p.tabPaths, path];
          return { ...p, tabPaths: nextTabs, activePath: path };
        }),
      );
      setFocusedPaneId(paneId);
      if (jumpLine !== undefined) {
        setJumpToLine((prev) => ({ line: jumpLine, col: 0, seq: (prev?.seq ?? 0) + 1 }));
      }
    };

    if (openFiles[relPath]) {
      attachToPane(relPath);
      return;
    }
    try {
      const fv = await fetchMarkdownFile(relPath);
      setOpenFiles((prev) =>
        prev[fv.path]
          ? prev
          : { ...prev, [fv.path]: { path: fv.path, content: fv.content, saved: fv.content, bytes: fv.bytes } },
      );
      attachToPane(fv.path);
    } catch (e) {
      setErrMsg(e instanceof Error ? e.message : String(e));
    }
  }, [focusedPaneId, openFiles]);

  useEffect(() => {
    if (initialFile) void openFile(initialFile);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialFile]);

  const closeTabInPane = (paneId: number, path: string) => {
    setPanes((prev) =>
      prev.map((p) => {
        if (p.id !== paneId) return p;
        const nextTabs = p.tabPaths.filter((t) => t !== path);
        const nextActive = p.activePath === path ? (nextTabs[nextTabs.length - 1] ?? '') : p.activePath;
        return { ...p, tabPaths: nextTabs, activePath: nextActive };
      }),
    );
  };

  const addSplitPane = () => {
    const id = nextPaneIdRef.current++;
    const seedPath = activePath;
    setPanes((prev) => [
      ...prev,
      {
        id,
        tabPaths: seedPath ? [seedPath] : [],
        activePath: seedPath,
      },
    ]);
    setFocusedPaneId(id);
  };

  const closePane = (paneId: number) => {
    setPanes((prev) => {
      if (prev.length <= 1) return prev;
      const next = prev.filter((p) => p.id !== paneId);
      if (focusedPaneId === paneId && next.length > 0) {
        setFocusedPaneId(next[next.length - 1].id);
      }
      return next;
    });
  };

  const updateTabContent = (path: string, next: string) => {
    setOpenFiles((prev) => {
      const cur = prev[path];
      if (!cur) return prev;
      return { ...prev, [path]: { ...cur, content: next } };
    });
  };

  const saveTab = useCallback(async (tab: OpenTab | null) => {
    if (!tab || saving) return;
    setSaving(true);
    setErrMsg(null);
    setStatusMsg(null);
    try {
      const saved = await saveSourceFile(token, tab.path, tab.content);
      setOpenFiles((prev) => ({
        ...prev,
        [saved.path]: { path: saved.path, content: tab.content, saved: saved.content, bytes: saved.bytes },
      }));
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
        data: { worktrees: res.worktrees, cache: prev.data?.cache ?? null, storage_env: prev.data?.storage_env },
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
        data: { worktrees: res.worktrees, cache: prev.data?.cache ?? null, storage_env: prev.data?.storage_env },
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
        data: { worktrees: res.worktrees, cache: prev.data?.cache ?? null, storage_env: prev.data?.storage_env },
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

  const dirtySet = useMemo(() => {
    const s = new Set<string>();
    for (const tab of Object.values(openFiles)) {
      if (tab.content !== tab.saved) s.add(tab.path);
    }
    return s;
  }, [openFiles]);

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
              <span className="sb-label" style={{ padding: 0 }}>Project</span>
              <div style={{ display: 'flex', gap: 4 }}>
                <button type="button" className="harness-badge harness-toggle" title="Quick Open (Ctrl+P / Shift+Shift)" onClick={() => setQuickOpen(true)}>
                  ⌕
                </button>
                <button type="button" className="harness-badge harness-toggle" title="Refresh files" onClick={() => void loadMeta()}>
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
            <div className="ide-tree-scroll" aria-label="Source files">
              {filteredFiles.length === 0 ? (
                <p className="harness-muted" style={{ padding: '6px 8px' }}>
                  {files.loading ? 'Scanning repo…' : 'No matching files.'}
                </p>
              ) : (
                <FileTree
                  files={filteredFiles}
                  activePath={activePath}
                  dirtySet={dirtySet}
                  filterActive={filter.trim().length > 0}
                  onOpenFile={(p) => void openFile(p)}
                />
              )}
            </div>
          </aside>

          <div className="ide-editor-col">
            <div className="ide-toolbar">
              <div className="ide-toolbar-left">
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
              </div>
              <div className="ide-tabs-actions">
                <button
                  type="button"
                  className="harness-badge harness-toggle"
                  onClick={addSplitPane}
                  title="Open another split editor pane (no limit)"
                >
                  + Split
                </button>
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

            <div className="ide-panes">
              {panes.map((pane) => {
                const isFocused = pane.id === focusedPaneId;
                const paneTab = pane.activePath ? openFiles[pane.activePath] ?? null : null;
                const paneMd = Boolean(paneTab && paneTab.path.toLowerCase().endsWith('.md'));
                const crumbs = paneTab ? paneTab.path.split('/') : [];

                return (
                  <div
                    key={pane.id}
                    className={`ide-pane-col ${isFocused && panes.length > 1 ? 'focused' : ''}`}
                    onMouseDown={() => setFocusedPaneId(pane.id)}
                  >
                    <div className="ide-tabs" role="tablist" aria-label={`Editor pane ${pane.id}`}>
                      {pane.tabPaths.map((tp) => {
                        const dirty = dirtySet.has(tp);
                        const base = tp.split('/').pop() ?? tp;
                        const active = tp === pane.activePath;
                        return (
                          <div key={tp} className={`ide-tab ${active ? 'on' : ''}`} title={tp}>
                            <button
                              type="button"
                              role="tab"
                              aria-selected={active}
                              onClick={() => {
                                setFocusedPaneId(pane.id);
                                setPanes((prev) => prev.map((p) => (p.id === pane.id ? { ...p, activePath: tp } : p)));
                              }}
                            >
                              {dirty ? '● ' : ''}{base}
                            </button>
                            <button
                              type="button"
                              className="ide-tab-x"
                              aria-label={`Close ${base}`}
                              onClick={(e) => { e.stopPropagation(); closeTabInPane(pane.id, tp); }}
                            >
                              ×
                            </button>
                          </div>
                        );
                      })}
                      {panes.length > 1 && (
                        <button
                          type="button"
                          className="ide-pane-close"
                          title="Close this split pane"
                          aria-label="Close split pane"
                          onClick={(e) => { e.stopPropagation(); closePane(pane.id); }}
                        >
                          ×
                        </button>
                      )}
                    </div>

                    <div className="ide-breadcrumb">
                      <span>{room}</span>
                      {crumbs.map((seg, i) => (
                        <span key={`${seg}:${i}`}>
                          <span className="bc-sep">›</span>
                          <span className={i === crumbs.length - 1 ? 'bc-last' : ''}>{seg}</span>
                        </span>
                      ))}
                    </div>

                    <div className="ide-editor-body">
                      {paneTab ? (
                        paneMd && previewMd && isFocused ? (
                          <div className="ide-md-preview">
                            <Markdown text={paneTab.content} />
                          </div>
                        ) : (
                          <CodeEditor
                            path={paneTab.path}
                            value={paneTab.content}
                            onChange={(next) => updateTabContent(paneTab.path, next)}
                            onSave={() => void saveTab(paneTab)}
                            lsp={isFocused ? activeLspConn : null}
                            diagnostics={diagMap[paneTab.path] ?? []}
                            jumpToLine={isFocused ? jumpToLine : null}
                            onNavigate={(targetPath, targetLine) => void openFile(targetPath, targetLine, pane.id)}
                            keymapPreset={keymapPreset}
                            onSendSelection={onSendToChat ? ({ path, startLine, endLine }) => {
                              const loc = startLine === endLine ? `${path}:L${startLine}` : `${path}:L${startLine}-L${endLine}`;
                              onSendToChat(`@${loc}`);
                            } : undefined}
                          />
                        )
                      ) : (
                        <div className="ide-empty">
                          <p><strong>{room}</strong></p>
                          <p className="harness-muted">Pick a file from the tree or press <code>Ctrl+P</code> / <code>Shift+Shift</code>. Click <strong>+ Split</strong> to open as many panes as you need.</p>
                        </div>
                      )}
                    </div>
                  </div>
                );
              })}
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
                        <button type="button" onClick={() => void openFile(d.path, d.line)}>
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
