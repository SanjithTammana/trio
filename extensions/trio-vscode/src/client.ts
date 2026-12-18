import * as fs from 'fs';
import * as path from 'path';

export interface ServerInfo {
  port: number;
  baseUrl: string;
}

export interface RoomState {
  room: string;
  room_id: string;
  paused: boolean;
  hop: number;
  budget: number;
  token: string;
  agents: Record<string, { running?: boolean; enabled?: boolean; model?: string | null; harness?: string }>;
  holds: string[];
  constraints: { item: string; notes: string[] }[];
}

export interface SpendSummary {
  total_runs: number;
  total_cost_usd: number;
  cache_hit_ratio: number;
}

export interface PrStatus {
  open: boolean;
  branch: string;
  number: number | null;
  state: string | null;
  url: string | null;
  ci: { passed: number; failed: number; pending: number };
}

export interface ContextSlice {
  query: string;
  est_tokens: number;
  budget_tokens: number;
  tokens_saved: number;
  included: { skill: string; block: string | null; score: number; est_tokens: number }[];
}

const REQUEST_TIMEOUT_MS = 5000;

/**
 * Read `<workspace>/.trio/server.json` and strictly validate it points to loopback `127.0.0.1`
 * with a numeric TCP port in `1..=65535`.
 */
export function discoverServer(workspaceRoot: string): ServerInfo | null {
  const serverJson = path.join(workspaceRoot, '.trio', 'server.json');
  try {
    const raw = fs.readFileSync(serverJson, 'utf8');
    const parsed = JSON.parse(raw) as { port?: unknown; host?: unknown };
    if (typeof parsed.port !== 'number' || !Number.isInteger(parsed.port)) {
      return null;
    }
    if (parsed.port < 1 || parsed.port > 65535) {
      return null;
    }
    if (parsed.host !== undefined && parsed.host !== '127.0.0.1' && parsed.host !== 'localhost') {
      return null;
    }
    return {
      port: parsed.port,
      baseUrl: `http://127.0.0.1:${parsed.port}`,
    };
  } catch {
    return null;
  }
}

async function fetchWithTimeout<T>(url: string, init?: RequestInit): Promise<T> {
  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), REQUEST_TIMEOUT_MS);
  try {
    const res = await fetch(url, { ...init, signal: ac.signal });
    if (!res.ok) {
      const msg = await res.text().catch(() => '');
      throw new Error(msg.trim() || `HTTP ${res.status}`);
    }
    if (res.status === 204) {
      return undefined as unknown as T;
    }
    return (await res.json()) as T;
  } finally {
    clearTimeout(timer);
  }
}

export class TrioClient {
  constructor(private readonly server: ServerInfo) {}

  get baseUrl(): string {
    return this.server.baseUrl;
  }

  getState(): Promise<RoomState> {
    return fetchWithTimeout<RoomState>(`${this.server.baseUrl}/api/state`);
  }

  getSpend(): Promise<SpendSummary> {
    return fetchWithTimeout<SpendSummary>(`${this.server.baseUrl}/api/spend`);
  }

  getPr(): Promise<PrStatus> {
    return fetchWithTimeout<PrStatus>(`${this.server.baseUrl}/api/pr`);
  }

  resolveContext(query: string, budget = 4000): Promise<ContextSlice> {
    const url = `${this.server.baseUrl}/api/context?q=${encodeURIComponent(query)}&budget=${encodeURIComponent(String(budget))}`;
    return fetchWithTimeout<ContextSlice>(url);
  }

  async say(token: string, summary: string, detail?: string): Promise<void> {
    await fetchWithTimeout<void>(`${this.server.baseUrl}/api/say`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Origin: this.server.baseUrl,
      },
      body: JSON.stringify({ token, summary, detail }),
    });
  }

  async interrupt(token: string, agent: string, steer?: string): Promise<void> {
    await fetchWithTimeout<void>(`${this.server.baseUrl}/api/interrupt`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Origin: this.server.baseUrl,
      },
      body: JSON.stringify({ token, agent, steer }),
    });
  }
}
