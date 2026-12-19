import { useEffect, useState } from 'react';
import {
  isNative,
  nativeBridge,
  type AgentInput,
  type LaunchState,
  type ModelInfo,
} from '../native-bridge';

type Mode = 'home' | 'setup';

const FALLBACK_MODELS: Record<string, ModelInfo[]> = {
  claude: [
    { id: 'default', label: 'Default', efforts: ['low', 'medium', 'high'], effort_in_id: false },
    { id: 'sonnet', label: 'Sonnet', efforts: ['low', 'medium', 'high'], effort_in_id: false },
    { id: 'opus', label: 'Opus', efforts: ['low', 'medium', 'high', 'max'], effort_in_id: false },
  ],
  codex: [
    { id: 'default', label: 'Default', efforts: ['low', 'medium', 'high'], effort_in_id: false },
  ],
};

const FALLBACK_HARNESSES = [
  { name: 'claude', label: 'Claude Code', attach: true, wake: false, agent: false },
  { name: 'codex', label: 'Codex', attach: true, wake: false, agent: false },
  { name: 'antigravity', label: 'Antigravity', attach: false, wake: false, agent: false },
  { name: 'command', label: 'Command', attach: false, wake: true, agent: false },
];

export function SetupPage({ initialMode, onDone }: { initialMode: Mode; onDone?: () => void }) {
  const native = isNative();
  const [mode, setMode] = useState<Mode>(initialMode);
  const [step, setStep] = useState<1 | 2>(1);
  const [state, setState] = useState<LaunchState | null>(null);
  const [dir, setDir] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [status, setStatus] = useState('');

  const [handle, setHandle] = useState('claude');
  const [harness, setHarness] = useState('claude');
  const [model, setModel] = useState('sonnet');
  const [effort, setEffort] = useState('high');
  const [roles, setRoles] = useState('build');

  useEffect(() => { setMode(initialMode); }, [initialMode]);

  useEffect(() => {
    if (!native) return;
    let alive = true;
    nativeBridge.getLaunchState().then(
      (s) => {
        if (!alive) return;
        setState(s);
        if (s.dir) setDir(s.dir);
        else if (s.prefs.last_room) setDir(s.prefs.last_room);
      },
      (e) => alive && setError(String((e as Error).message)),
    );
    return () => { alive = false; };
  }, [native]);

  const modelsMap = state?.models && Object.keys(state.models).length > 0 ? state.models : FALLBACK_MODELS;
  const harnesses = state?.harnesses && state.harnesses.length > 0 ? state.harnesses : FALLBACK_HARNESSES;
  const modelList = modelsMap[harness] ?? [];
  const selectedModel = modelList.find((m) => m.id === model) ?? modelList[0];
  const efforts = selectedModel?.efforts ?? [];

  const pick = async () => {
    if (!native) return;
    setError('');
    try {
      const chosen = await nativeBridge.pickFolder(dir || undefined);
      if (chosen) setDir(chosen);
    } catch (e) {
      setError(String((e as Error).message));
    }
  };

  const openRoom = async (target: string, complete = false) => {
    const clean = target.trim();
    if (!clean) {
      setError('Enter or choose a project folder first.');
      return;
    }
    if (!native) {
      setStatus(`Browser preview: would open ${clean}`);
      return;
    }
    setBusy(true);
    setError('');
    setStatus(complete ? 'Finishing setup and starting room…' : 'Starting room…');
    try {
      const res = complete
        ? await nativeBridge.completeSetup(clean)
        : await nativeBridge.openRoom(clean);
      onDone?.();
      window.location.href = res.url;
    } catch (e) {
      setError(String((e as Error).message));
      setStatus('');
    } finally {
      setBusy(false);
    }
  };

  const addAgent = async () => {
    const cleanDir = dir.trim();
    const cleanHandle = handle.trim();
    if (!cleanDir || !cleanHandle) {
      setError('Project folder and agent handle are required.');
      return;
    }
    if (!native) {
      setStatus(`Browser preview: would bind @${cleanHandle} (${harness})`);
      return;
    }
    const agent: AgentInput = {
      handle: cleanHandle,
      harness,
      model,
      effort,
      wake: '',
      acp: '',
      env: [],
      session: '',
      roles,
    };
    setBusy(true);
    setError('');
    try {
      await nativeBridge.bindAgent(cleanDir, agent);
      setStatus(`Added @${cleanHandle} to ${cleanDir}`);
    } catch (e) {
      setError(String((e as Error).message));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="setup-shell">
      <header className="setup-top">
        <span className="setup-brand">trio</span>
        <div className="setup-row">
          {mode === 'setup' ? (
            <button
              className="setup-btn quiet"
              type="button"
              onClick={() => (dir.trim() ? openRoom(dir, true) : setMode('home'))}
            >
              Skip setup
            </button>
          ) : (
            <button
              className="setup-btn quiet"
              type="button"
              onClick={() => { setMode('setup'); setStep(1); }}
            >
              Run setup
            </button>
          )}
        </div>
      </header>

      <main className="setup-wrap">
        <section className="setup-card" aria-label={mode === 'home' ? 'Rooms' : 'Setup'}>
          <div className="setup-grid">
            <div className="setup-aside">
              <span className="setup-eyebrow">
                {mode === 'home' ? 'Desktop · Rooms' : `Step ${step} of 2`}
              </span>
              <h1>
                {mode === 'home'
                  ? 'Open a project folder'
                  : step === 1
                    ? 'Pick a project folder'
                    : 'Connect agents'}
              </h1>
              <p className="setup-copy">
                {mode === 'home'
                  ? 'Pick an existing room or choose any folder to launch Trio with full Chat, Map, built-in IDE, Tools, Metrics, and Settings.'
                  : step === 1
                    ? 'Each folder becomes a room. Trio keeps chat history inside .trio/ and follows its git repo and GitHub pull requests.'
                    : 'Configure one or more agents with clickable Model and Effort pills. You can always switch models live from the sidebar.'}
              </p>
              {dir.trim() && (
                <div className="setup-section">
                  <span className="setup-label">Selected folder</span>
                  <code style={{ overflowWrap: 'anywhere', fontSize: 12 }}>{dir.trim()}</code>
                </div>
              )}
              {(state?.found_agents.length ?? 0) > 0 && (
                <div className="setup-section">
                  <span className="setup-label">Detected on this machine</span>
                  <div className="setup-pills">
                    {state?.found_agents.map((a) => (
                      <span key={a.name} className="harness-badge">{a.label} · {a.state}</span>
                    ))}
                  </div>
                </div>
              )}
            </div>

            <div className="setup-main">
              {mode === 'home' ? (
                <>
                  <div className="setup-section">
                    <span className="setup-label">Project path</span>
                    <div className="setup-row">
                      {(!state || state.has_picker) && native && (
                        <button className="setup-btn" type="button" onClick={pick} disabled={busy}>
                          Choose folder…
                        </button>
                      )}
                      <input
                        type="text"
                        value={dir}
                        onChange={(e) => setDir(e.target.value)}
                        placeholder="C:\code\my-app"
                        aria-label="Project folder path"
                      />
                      <button className="setup-btn primary" type="button" onClick={() => openRoom(dir)} disabled={busy || !dir.trim()}>
                        Open
                      </button>
                    </div>
                  </div>
                  {(state?.rooms.length ?? 0) > 0 && (
                    <div className="setup-list">
                      <span className="setup-label">Your rooms</span>
                      {state?.rooms.map((r) => (
                        <button key={r.path} type="button" className="setup-room" onClick={() => openRoom(r.path)} disabled={busy}>
                          <strong>{r.name}</strong>
                          <span>{r.path}</span>
                        </button>
                      ))}
                    </div>
                  )}
                </>
              ) : step === 1 ? (
                <>
                  <div className="setup-section">
                    <span className="setup-label">Folder</span>
                    <div className="setup-row">
                      {(!state || state.has_picker) && native && (
                        <button className="setup-btn" type="button" onClick={pick} disabled={busy}>
                          Choose folder…
                        </button>
                      )}
                      <input
                        type="text"
                        value={dir}
                        onChange={(e) => setDir(e.target.value)}
                        placeholder="or type a path, like C:\code\my-app"
                        aria-label="Project folder path"
                      />
                    </div>
                  </div>
                  {(state?.rooms.length ?? 0) > 0 && (
                    <div className="setup-list">
                      <span className="setup-label">Or one of your rooms</span>
                      {state?.rooms.map((r) => (
                        <button key={r.path} type="button" className="setup-room" onClick={() => setDir(r.path)}>
                          <strong>{r.name}</strong>
                          <span>{r.path}</span>
                        </button>
                      ))}
                    </div>
                  )}
                  <div className="setup-row">
                    <button className="setup-btn" type="button" onClick={() => setMode('home')}>
                      Back
                    </button>
                    <button className="setup-btn primary" type="button" onClick={() => setStep(2)} disabled={!dir.trim()}>
                      Continue
                    </button>
                  </div>
                </>
              ) : (
                <>
                  <div className="setup-section">
                    <span className="setup-label">Harness</span>
                    <div className="setup-pills">
                      {harnesses.map((h) => (
                        <button
                          key={h.name}
                          type="button"
                          className={`setup-pill ${harness === h.name ? 'on' : ''}`}
                          onClick={() => {
                            setHarness(h.name);
                            setHandle(h.name);
                            setModel('');
                            setEffort('');
                          }}
                        >
                          {h.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="setup-section">
                    <span className="setup-label">Handle &amp; Roles</span>
                    <div className="setup-row">
                      <input
                        type="text"
                        value={handle}
                        onChange={(e) => setHandle(e.target.value)}
                        placeholder="handle (e.g. claude)"
                        aria-label="Agent handle"
                      />
                      <input
                        type="text"
                        value={roles}
                        onChange={(e) => setRoles(e.target.value)}
                        placeholder="roles (e.g. build, review)"
                        aria-label="Agent roles"
                      />
                    </div>
                  </div>

                  {modelList.length > 0 && (
                    <div className="setup-section">
                      <span className="setup-label">Model</span>
                      <div className="setup-pills">
                        {modelList.map((m) => (
                          <button
                            key={m.id}
                            type="button"
                            className={`setup-pill ${model === m.id ? 'on' : ''}`}
                            onClick={() => { setModel(m.id); setEffort(''); }}
                          >
                            {m.label || m.id}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {efforts.length > 0 && (
                    <div className="setup-section">
                      <span className="setup-label">Effort</span>
                      <div className="setup-pills">
                        {efforts.map((ef) => (
                          <button
                            key={ef}
                            type="button"
                            className={`setup-pill ${effort === ef ? 'on' : ''}`}
                            onClick={() => setEffort(ef)}
                          >
                            {ef}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  <div className="setup-row">
                    <button className="setup-btn" type="button" onClick={() => setStep(1)} disabled={busy}>
                      Back
                    </button>
                    <button className="setup-btn" type="button" onClick={addAgent} disabled={busy || !handle.trim()}>
                      Add agent
                    </button>
                    <button className="setup-btn primary" type="button" onClick={() => openRoom(dir, true)} disabled={busy}>
                      Open room
                    </button>
                  </div>
                </>
              )}
              {error && <p className="setup-err">{error}</p>}
              {status && <p className="setup-ok">{status}</p>}
            </div>
          </div>
        </section>
      </main>
    </div>
  );
}
