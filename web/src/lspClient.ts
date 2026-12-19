import { wsUrl } from './api';

export interface LspDiagnostic {
  path: string;
  line: number; // 0-based
  character: number; // 0-based
  endLine: number;
  endCharacter: number;
  severity: 'error' | 'warning' | 'info' | 'hint';
  message: string;
  source?: string;
}

export function lspLangForPath(path: string): string | null {
  const lower = path.toLowerCase();
  if (lower.endsWith('.rs')) return 'rust';
  if (lower.endsWith('.ts') || lower.endsWith('.tsx') || lower.endsWith('.js') || lower.endsWith('.jsx') || lower.endsWith('.mjs') || lower.endsWith('.cjs')) {
    return 'typescript';
  }
  if (lower.endsWith('.py')) return 'python';
  if (lower.endsWith('.go')) return 'go';
  return null;
}

function lspLanguageId(path: string): string {
  const lower = path.toLowerCase();
  if (lower.endsWith('.rs')) return 'rust';
  if (lower.endsWith('.tsx')) return 'typescriptreact';
  if (lower.endsWith('.ts')) return 'typescript';
  if (lower.endsWith('.jsx')) return 'javascriptreact';
  if (lower.endsWith('.js') || lower.endsWith('.mjs') || lower.endsWith('.cjs')) return 'javascript';
  if (lower.endsWith('.py')) return 'python';
  if (lower.endsWith('.go')) return 'go';
  return 'plaintext';
}

export function toFileUri(path: string, root?: string): string {
  const cleanRel = path.replace(/\\/g, '/').replace(/^\/+/, '');
  if (root) {
    const cleanRoot = root.replace(/\\/g, '/').replace(/\/+$/, '');
    const joined = `${cleanRoot}/${cleanRel}`;
    return joined.startsWith('/') ? `file://${joined}` : `file:///${joined}`;
  }
  return `file:///${cleanRel}`;
}

export function fromFileUri(uri: string, root?: string): string {
  let s = uri.replace(/^file:\/\/\//, '').replace(/^file:\/\//, '');
  try {
    s = decodeURIComponent(s);
  } catch {
    // leave raw
  }
  if (root) {
    const cleanRoot = root.replace(/\\/g, '/').replace(/\/+$/, '');
    if (s.toLowerCase().startsWith(cleanRoot.toLowerCase())) {
      return s.slice(cleanRoot.length).replace(/^\/+/, '');
    }
  }
  return s;
}

type Pending = {
  resolve: (val: unknown) => void;
  reject: (err: Error) => void;
  timer: number;
};

type DiagHandler = (path: string, items: LspDiagnostic[]) => void;

export class LspConnection {
  private ws: WebSocket | null = null;
  private ready: Promise<boolean>;
  private resolveReady!: (ok: boolean) => void;
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private versions = new Map<string, number>();
  private closed = false;
  private readonly roomRoot?: string;
  private readonly onDiag: DiagHandler;

  constructor(token: string, lang: string, roomRoot: string | undefined, onDiag: DiagHandler) {
    this.roomRoot = roomRoot;
    this.onDiag = onDiag;
    this.ready = new Promise<boolean>((res) => {
      this.resolveReady = res;
    });

    try {
      const ws = new WebSocket(wsUrl(`/ws/lsp/${encodeURIComponent(lang)}?token=${encodeURIComponent(token)}`));
      this.ws = ws;

      ws.onopen = () => {
        void this.initialize();
      };

      ws.onmessage = (ev) => {
        if (typeof ev.data !== 'string') return;
        let msg: Record<string, unknown>;
        try {
          msg = JSON.parse(ev.data) as Record<string, unknown>;
        } catch {
          return;
        }
        if (typeof msg.id === 'number') {
          const p = this.pending.get(msg.id);
          if (p) {
            this.pending.delete(msg.id);
            window.clearTimeout(p.timer);
            if (msg.error) {
              p.reject(new Error(String((msg.error as Record<string, unknown>).message ?? 'LSP error')));
            } else {
              p.resolve(msg.result);
            }
          }
          return;
        }
        if (msg.method === 'trio/lspUnavailable') {
          this.resolveReady(false);
          this.dispose();
          return;
        }
        if (msg.method === 'textDocument/publishDiagnostics' && msg.params && typeof msg.params === 'object') {
          const params = msg.params as { uri?: string; diagnostics?: Array<Record<string, unknown>> };
          if (!params.uri || !Array.isArray(params.diagnostics)) return;
          const relPath = fromFileUri(params.uri, this.roomRoot);
          const items: LspDiagnostic[] = params.diagnostics.map((d) => {
            const range = (d.range as { start?: { line?: number; character?: number }; end?: { line?: number; character?: number } }) ?? {};
            const sevNum = typeof d.severity === 'number' ? d.severity : 1;
            const severity: LspDiagnostic['severity'] =
              sevNum === 1 ? 'error' : sevNum === 2 ? 'warning' : sevNum === 3 ? 'info' : 'hint';
            return {
              path: relPath,
              line: range.start?.line ?? 0,
              character: range.start?.character ?? 0,
              endLine: range.end?.line ?? range.start?.line ?? 0,
              endCharacter: range.end?.character ?? range.start?.character ?? 0,
              severity,
              message: String(d.message ?? ''),
              source: typeof d.source === 'string' ? d.source : undefined,
            };
          });
          this.onDiag(relPath, items);
        }
      };

      ws.onerror = () => {
        this.resolveReady(false);
      };

      ws.onclose = () => {
        this.closed = true;
        this.resolveReady(false);
        for (const p of this.pending.values()) {
          window.clearTimeout(p.timer);
          p.reject(new Error('LSP closed'));
        }
        this.pending.clear();
      };
    } catch {
      this.resolveReady(false);
    }
  }

  private async initialize() {
    try {
      await this.rawRequest('initialize', {
        processId: null,
        rootUri: this.roomRoot ? toFileUri('', this.roomRoot) : null,
        capabilities: {
          textDocument: {
            completion: { completionItem: { snippetSupport: false } },
            hover: { contentFormat: ['plaintext', 'markdown'] },
            definition: {},
            publishDiagnostics: {},
          },
        },
      });
      this.notify('initialized', {});
      this.resolveReady(true);
    } catch {
      this.resolveReady(false);
    }
  }

  private rawRequest(method: string, params: unknown): Promise<unknown> {
    if (this.closed || !this.ws || this.ws.readyState !== WebSocket.OPEN) {
      return Promise.reject(new Error('LSP not connected'));
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = window.setTimeout(() => {
        this.pending.delete(id);
        reject(new Error('LSP timeout'));
      }, 4000);
      this.pending.set(id, { resolve, reject, timer });
      this.ws?.send(JSON.stringify({ jsonrpc: '2.0', id, method, params }));
    });
  }

  private notify(method: string, params: unknown) {
    if (this.closed || !this.ws || this.ws.readyState !== WebSocket.OPEN) return;
    this.ws.send(JSON.stringify({ jsonrpc: '2.0', method, params }));
  }

  async didOpenOrChange(path: string, text: string) {
    const ok = await this.ready;
    if (!ok) return;
    const uri = toFileUri(path, this.roomRoot);
    const prev = this.versions.get(uri);
    if (prev === undefined) {
      this.versions.set(uri, 1);
      this.notify('textDocument/didOpen', {
        textDocument: { uri, languageId: lspLanguageId(path), version: 1, text },
      });
    } else {
      const next = prev + 1;
      this.versions.set(uri, next);
      this.notify('textDocument/didChange', {
        textDocument: { uri, version: next },
        contentChanges: [{ text }],
      });
    }
  }

  async completion(path: string, line: number, character: number): Promise<Array<{ label: string; detail?: string }>> {
    const ok = await this.ready;
    if (!ok) return [];
    try {
      const res = await this.rawRequest('textDocument/completion', {
        textDocument: { uri: toFileUri(path, this.roomRoot) },
        position: { line, character },
      });
      const list = Array.isArray(res)
        ? res
        : res && typeof res === 'object' && Array.isArray((res as { items?: unknown[] }).items)
          ? (res as { items: unknown[] }).items
          : [];
      return list
        .slice(0, 40)
        .map((it) => {
          const obj = it as { label?: string; detail?: string };
          return { label: String(obj.label ?? ''), detail: obj.detail };
        })
        .filter((it) => it.label.length > 0);
    } catch {
      return [];
    }
  }

  async hover(path: string, line: number, character: number): Promise<string | null> {
    const ok = await this.ready;
    if (!ok) return null;
    try {
      const res = (await this.rawRequest('textDocument/hover', {
        textDocument: { uri: toFileUri(path, this.roomRoot) },
        position: { line, character },
      })) as { contents?: unknown } | null;
      if (!res?.contents) return null;
      const c = res.contents;
      if (typeof c === 'string') return c;
      if (Array.isArray(c)) {
        return c
          .map((p) => (typeof p === 'string' ? p : String((p as { value?: string }).value ?? '')))
          .filter(Boolean)
          .join('\n');
      }
      if (typeof c === 'object' && 'value' in c) {
        return String((c as { value?: string }).value ?? '');
      }
      return null;
    } catch {
      return null;
    }
  }

  async definition(path: string, line: number, character: number): Promise<{ path: string; line: number } | null> {
    const ok = await this.ready;
    if (!ok) return null;
    try {
      const res = await this.rawRequest('textDocument/definition', {
        textDocument: { uri: toFileUri(path, this.roomRoot) },
        position: { line, character },
      });
      const first = Array.isArray(res) ? res[0] : res;
      if (!first || typeof first !== 'object') return null;
      const obj = first as {
        uri?: string;
        targetUri?: string;
        range?: { start?: { line?: number } };
        targetSelectionRange?: { start?: { line?: number } };
      };
      const uri = obj.uri ?? obj.targetUri;
      if (!uri) return null;
      const targetLine = obj.range?.start?.line ?? obj.targetSelectionRange?.start?.line ?? 0;
      return { path: fromFileUri(uri, this.roomRoot), line: targetLine };
    } catch {
      return null;
    }
  }

  dispose() {
    this.closed = true;
    try {
      this.ws?.close();
    } catch {
      // ignore
    }
    this.ws = null;
  }
}
