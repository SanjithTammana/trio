import { useEffect, useRef, useState } from 'react';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import '@xterm/xterm/css/xterm.css';
import { wsUrl, type WorktreeInfo } from '../api';

export function TerminalPane({
  token,
  worktrees,
  activeCwd,
  onChangeCwd,
  pendingCommand,
}: {
  token: string;
  worktrees: WorktreeInfo[];
  activeCwd: string;
  onChangeCwd: (cwd: string) => void;
  pendingCommand?: { cmd: string; seq: number } | null;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const [status, setStatus] = useState<'connecting' | 'connected' | 'disconnected'>('connecting');
  const [sessionSeq, setSessionSeq] = useState(0);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const term = new Terminal({
      cursorBlink: true,
      fontSize: 12.5,
      fontFamily: "ui-monospace, 'Cascadia Mono', 'SF Mono', Menlo, Consolas, monospace",
      theme: {
        background: '#111317',
        foreground: '#e5e7eb',
        cursor: '#60a5fa',
      },
    });
    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.open(host);
    termRef.current = term;

    const safeFit = () => {
      try {
        fitAddon.fit();
      } catch {
        // Ignore transient zero-size layout before paint.
      }
    };
    safeFit();

    const params = new URLSearchParams({
      token,
      cols: String(Math.max(20, term.cols || 80)),
      rows: String(Math.max(5, term.rows || 24)),
    });
    if (activeCwd) params.set('cwd', activeCwd);

    setStatus('connecting');
    const ws = new WebSocket(wsUrl(`/ws/pty?${params.toString()}`));
    ws.binaryType = 'arraybuffer';
    wsRef.current = ws;

    ws.onopen = () => {
      setStatus('connected');
      safeFit();
      ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }));
    };

    ws.onmessage = (ev) => {
      if (typeof ev.data === 'string') {
        term.write(ev.data);
      } else if (ev.data instanceof ArrayBuffer) {
        term.write(new Uint8Array(ev.data));
      }
    };

    ws.onclose = () => {
      setStatus('disconnected');
      term.write('\r\n[session closed]\r\n');
    };

    ws.onerror = () => {
      setStatus('disconnected');
    };

    const dataDisp = term.onData((data) => {
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(data);
      }
    });

    const ro = new ResizeObserver(() => {
      safeFit();
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }));
      }
    });
    ro.observe(host);

    return () => {
      ro.disconnect();
      dataDisp.dispose();
      ws.close();
      wsRef.current = null;
      term.dispose();
      termRef.current = null;
    };
  }, [token, activeCwd, sessionSeq]);

  useEffect(() => {
    if (!pendingCommand) return;
    const ws = wsRef.current;
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(`${pendingCommand.cmd}\r`);
    }
  }, [pendingCommand]);

  return (
    <div className="ide-terminal-wrap">
      <div className="ide-terminal-bar">
        <label className="ide-terminal-cwd">
          <span className="harness-muted">Cwd:</span>
          <select
            value={activeCwd}
            onChange={(e) => onChangeCwd(e.target.value)}
            aria-label="Terminal working directory"
          >
            <option value="">Room root</option>
            {worktrees.map((w) => (
              <option key={w.path} value={w.path}>
                {w.branch}{w.is_main ? ' (main)' : ''}
              </option>
            ))}
          </select>
        </label>
        <span className={`harness-badge ${status === 'connected' ? 'ok' : ''}`}>
          {status}
        </span>
        <button
          type="button"
          className="harness-badge harness-toggle"
          onClick={() => termRef.current?.clear()}
        >
          Clear
        </button>
        <button
          type="button"
          className="harness-badge harness-toggle"
          onClick={() => setSessionSeq((s) => s + 1)}
        >
          Restart
        </button>
      </div>
      <div className="ide-terminal-host" ref={hostRef} />
    </div>
  );
}
